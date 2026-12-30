use std::{cell::RefCell, rc::Rc};

use yuyib_input::{KeyStroke, KeyboardTextInput, TextKeyFilter};
use yuyib_platform::winit::{
    application::ApplicationHandler,
    dpi::{PhysicalPosition, PhysicalSize},
    event::{DeviceEvent, DeviceId, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop},
    window::{Window, WindowId},
};
use yuyib_ui::{Point, Rect, Size};
use yuyib_ui_text::TextEditor;

use super::{NativeTextInput, TextInputResponse};
use crate::{
    Application, ApplicationError, ApplicationHost, ApplicationUiError, NativeUiTextError,
};

#[cfg(all(windows, feature = "windows-accessibility"))]
mod access;

impl Application {
    /// Runs one field in the application's existing event and presentation lifecycle.
    ///
    /// `bounds` receives the physical client size at startup and on resize.
    /// Field paint follows `on_render` and precedes any retained UI. Consumed
    /// keystrokes and primary clicks stay out of underlying buttons. The host
    /// enables native IME only while the editor has focus.
    /// When a raw event hook drives a [`yuyib_input::WinitProfileAdapter`],
    /// call [`yuyib_input::WinitProfileAdapter::release_keyboard`] on focus
    /// gain in `on_response`. For a retained `ViewState` route events through
    /// [`yuyib_input::WinitProfileAdapter::route_keyboard_event`] directly.
    /// For Windows UI Automation use `run_with_accessible_text_input` with
    /// the `windows-accessibility` feature.
    ///
    /// # Errors
    /// Returns the same lifecycle failures as [`Self::run`], plus field
    /// measurement and drawing errors. Rejected edits go to `on_response`.
    pub fn run_with_text_input(
        self,
        input: NativeTextInput,
        bounds: impl Fn(Size) -> Rect,
        on_response: impl FnMut(&TextEditor, TextInputResponse),
    ) -> Result<(), ApplicationError> {
        self.run_field(
            input,
            bounds,
            on_response,
            #[cfg(all(windows, feature = "windows-accessibility"))]
            None,
        )
    }

    /// Runs [`Self::run_with_text_input`] with a named Windows UI Automation
    /// field on the same window and GPU surface. Requires `windows-accessibility`.
    /// The provider is installed before first show. It never requests OS focus.
    ///
    /// # Errors
    /// Returns the ordinary application errors and [`ApplicationUiError::TextAccess`]
    /// if the provider cannot be installed or its snapshot cannot be represented.
    #[cfg(all(windows, feature = "windows-accessibility"))]
    pub fn run_with_accessible_text_input(
        self,
        input: NativeTextInput,
        access: crate::WindowsTextAccess,
        bounds: impl Fn(Size) -> Rect,
        on_response: impl FnMut(&TextEditor, TextInputResponse),
    ) -> Result<(), ApplicationError> {
        access::validate_initial(&input, &access.label)
            .map_err(crate::WindowsTextError::Snapshot)?;
        self.run_field(input, bounds, on_response, Some(access))
    }

    fn run_field(
        mut self,
        input: NativeTextInput,
        bounds: impl Fn(Size) -> Rect,
        on_response: impl FnMut(&TextEditor, TextInputResponse),
        #[cfg(all(windows, feature = "windows-accessibility"))] access: Option<
            crate::WindowsTextAccess,
        >,
    ) -> Result<(), ApplicationError> {
        let field = Rc::new(RefCell::new(Field {
            input,
            failure: None,
            keys: TextKeyFilter::default(),
        }));
        let paint = Rc::clone(&field);
        let mut previous = self.on_render.take();
        self.on_render = Some(Box::new(move |frame| {
            if let Some(callback) = &mut previous {
                callback(frame);
            }
            let mut field = paint.borrow_mut();
            field.failure = field.input.draw(frame).err();
        }));

        let event_loop = EventLoop::new().map_err(ApplicationError::EventLoop)?;
        #[cfg(feature = "webview")]
        if let Some(webview) = &self.webview {
            webview.install_event_loop_proxy(event_loop.create_proxy());
        }
        let mut host = TextHost {
            #[cfg(all(windows, feature = "windows-accessibility"))]
            access: access.map(|config| access::Provider::new(config, event_loop.create_proxy())),
            app: ApplicationHost::new(self),
            field,
            bounds,
            clip: client_clip(PhysicalSize::new(0, 0)),
            on_response,
        };
        let result = event_loop.run_app(&mut host);
        #[cfg(feature = "webview")]
        host.app.close_webview();
        result.map_err(ApplicationError::EventLoop)?;
        host.app.failure.map_or(Ok(()), Err)
    }
}

struct Field {
    input: NativeTextInput,
    failure: Option<NativeUiTextError>,
    keys: TextKeyFilter,
}

impl KeyboardTextInput for NativeTextInput {
    type Response = TextInputResponse;

    fn has_text_focus(&self) -> bool {
        self.editor().is_focused()
    }

    fn blur_text(&mut self) {
        self.set_focused(false);
    }

    fn text_key(&mut self, key: KeyStroke<'_>) -> TextInputResponse {
        self.handle_key(key.key, key.state, key.text)
    }

    fn text_window_event(&mut self, event: &WindowEvent) -> TextInputResponse {
        self.handle_window_event(event)
    }
}

// The standalone host also accepts Tab to enter its one field. Releases
// must reach a key pressed in the application before the field took focus.
pub(super) fn field_key(
    field: &mut NativeTextInput,
    keys: &mut TextKeyFilter,
    key: KeyStroke<'_>,
) -> (TextInputResponse, bool) {
    use TextInputResponse::Ignored;
    if !field.window_focused {
        return (Ignored, true);
    }
    let owned = field.has_text_focus();
    let Some(response) = keys.route(key, field.modifiers, field) else {
        return (Ignored, key.state.is_pressed());
    };
    let consumed = owned || !matches!(response, Ignored);
    (response, consumed)
}

impl Field {
    fn route(&mut self, event: &WindowEvent) -> (TextInputResponse, bool) {
        if let Some(key) = KeyStroke::from_window_event(event) {
            return field_key(&mut self.input, &mut self.keys, key);
        }
        let response = self.input.handle_window_event(event);
        if !self.input.has_text_focus() || matches!(event, WindowEvent::Ime(_)) {
            self.keys.reset();
        }
        let consumed = match event {
            WindowEvent::Ime(_) => true,
            WindowEvent::MouseInput { .. } => !matches!(
                response,
                TextInputResponse::Ignored | TextInputResponse::Blurred
            ),
            _ => false,
        };
        (response, consumed)
    }
}

// ApplicationHost owns window creation, presentation and the runtime.
// The restricted public event callback intentionally has no native window handle.
struct TextHost<B, F> {
    // Drop the subclass before the application releases the HWND.
    #[cfg(all(windows, feature = "windows-accessibility"))]
    access: Option<access::Provider>,
    app: ApplicationHost,
    field: Rc<RefCell<Field>>,
    bounds: B,
    clip: Rect,
    on_response: F,
}

fn client_clip(size: PhysicalSize<u32>) -> Rect {
    Rect {
        origin: Point::new(0, 0),
        size: Size::new(size.width, size.height),
    }
}

impl<B: Fn(Size) -> Rect, F: FnMut(&TextEditor, TextInputResponse)> TextHost<B, F> {
    fn resize(&mut self, size: PhysicalSize<u32>) {
        self.clip = client_clip(size);
        if size.width == 0 || size.height == 0 {
            return;
        }
        let bounds = (self.bounds)(Size::new(size.width, size.height));
        let mut field = self.field.borrow_mut();
        if let Err(error) = field.input.set_bounds(bounds) {
            (self.on_response)(
                field.input.editor(),
                TextInputResponse::LayoutRejected(error),
            );
        }
    }

    fn sync_field(&mut self, _events: &ActiveEventLoop) {
        let Some(window) = &self.app.window else {
            return;
        };
        self.field
            .borrow_mut()
            .input
            .sync_ime(window.raw(), self.clip);
        #[cfg(all(windows, feature = "windows-accessibility"))]
        if let Some(access) = &mut self.access
            && let Err(error) = access.publish(&self.field, self.clip)
        {
            self.app.fail(_events, error.into());
        }
    }

    fn respond(&mut self, response: TextInputResponse) {
        (self.on_response)(self.field.borrow().input.editor(), response);
        if let Some(window) = &self.app.window {
            window.request_redraw();
        }
    }

    fn route_field(&mut self, event: &WindowEvent) -> (TextInputResponse, bool) {
        #[cfg(all(windows, feature = "windows-accessibility"))]
        if let Some(provider) = &mut self.access {
            return provider.route_native(&self.field, event);
        }
        self.field.borrow_mut().route(event)
    }
}

impl NativeTextInput {
    /// Synchronizes the field's focus, cancellation and candidate position
    /// with its Winit window. Use one field per window. Low-level hosts call
    /// this after routing input, assistive actions, IME events and resizes.
    /// The clip is in physical client pixels.
    pub fn sync_ime(&mut self, window: &Window, clip: Rect) {
        let focused = self.window_focused && self.editor().is_focused();
        if std::mem::take(&mut self.reset_ime) && self.ime_requested {
            window.set_ime_allowed(false);
            self.ime_requested = false;
        }
        if focused != self.ime_requested {
            window.set_ime_allowed(focused);
            self.ime_requested = focused;
        }
        if self.ime_enabled
            && let Some(area) = self.ime_area_with_clip(clip)
        {
            window.set_ime_cursor_area(
                PhysicalPosition::new(area.origin.x, area.origin.y),
                PhysicalSize::new(area.size.width, area.size.height),
            );
        }
    }
}

impl<B: Fn(Size) -> Rect, F: FnMut(&TextEditor, TextInputResponse)> ApplicationHandler
    for TextHost<B, F>
{
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if events.exiting() {
            return;
        }
        #[cfg(all(windows, feature = "windows-accessibility"))]
        if self.access.is_some() {
            self.resume_access(events);
            return;
        }
        self.app.resumed(events);
        if let Some(window) = &self.app.window {
            self.resize(window.physical_size());
            self.sync_field(events);
        }
    }

    #[cfg(all(windows, feature = "windows-accessibility"))]
    fn suspended(&mut self, events: &ActiveEventLoop) {
        if self.access.is_none() || self.app.window.is_none() || events.exiting() {
            return;
        }
        let response = {
            let mut field = self.field.borrow_mut();
            field.keys.reset();
            field.input.window_focused = false;
            field.input.pointer = None;
            field.input.modifiers = Default::default();
            field.input.set_focused(false)
        };
        if !matches!(response, TextInputResponse::Ignored) {
            self.respond(response);
        }
        self.sync_field(events);
    }

    #[cfg(all(windows, feature = "windows-accessibility"))]
    fn exiting(&mut self, _events: &ActiveEventLoop) {
        self.access = None;
    }

    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(window) = &self.app.window else {
            return;
        };
        if window.raw().id() != id || events.exiting() {
            return;
        }
        #[cfg(all(windows, feature = "windows-accessibility"))]
        if matches!(event, WindowEvent::Focused(true))
            && self.access.as_ref().is_some_and(access::Provider::hidden)
        {
            self.app
                .fail(events, crate::WindowsTextError::Activated.into());
            return;
        }
        match &event {
            WindowEvent::Resized(size) => self.resize(*size),
            WindowEvent::ScaleFactorChanged { .. } => self.resize(window.physical_size()),
            WindowEvent::Destroyed => {
                events.exit();
                return;
            }
            _ => {}
        }
        let (response, consumed) = self.route_field(&event);
        let updated = matches!(
            response,
            TextInputResponse::Updated
                | TextInputResponse::Blurred
                | TextInputResponse::Submitted
                | TextInputResponse::Cancelled
        );
        if !matches!(response, TextInputResponse::Ignored) {
            self.respond(response);
        }
        if updated
            || matches!(
                event,
                WindowEvent::Ime(_)
                    | WindowEvent::Focused(_)
                    | WindowEvent::Resized(_)
                    | WindowEvent::ScaleFactorChanged { .. }
            )
        {
            self.sync_field(events);
        }
        if !consumed && !events.exiting() {
            self.app.window_event(events, id, event);
        }
        if let Some(error) = self.field.borrow_mut().failure.take() {
            self.app.fail(
                events,
                ApplicationError::Ui(ApplicationUiError::TextRender(error)),
            );
        }
    }

    fn device_event(&mut self, events: &ActiveEventLoop, id: DeviceId, event: DeviceEvent) {
        self.app.device_event(events, id, event);
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        #[cfg(all(windows, feature = "windows-accessibility"))]
        if self.access.as_ref().is_some_and(access::Provider::hidden) && !events.exiting() {
            self.idle_hidden(events);
            return;
        }
        self.app.about_to_wait(events);
    }

    fn user_event(&mut self, events: &ActiveEventLoop, (): ()) {
        #[cfg(all(windows, feature = "windows-accessibility"))]
        if self.access.is_some() && !events.exiting() {
            self.dispatch_access(events);
        }
        self.app.user_event(events, ());
    }
}
