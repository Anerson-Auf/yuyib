use std::{cell::RefCell, rc::Rc};

use yuyib_input::{KeyStroke, KeyboardTextInput};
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
#[cfg(all(windows, feature = "windows-accessibility"))]
pub use access::group::{NativeTextGroup, TextFieldState, TextGroupError};
mod overlay;
pub use overlay::NativeTextOverlay;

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
    /// the `windows-accessibility` feature, or `run_with_accessible_text_group`
    /// for several editors on one HWND.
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

    /// Runs the retained UI with Windows UI Automation on the application HWND.
    /// Exposes visible buttons, checkboxes and switches. The existing Winit
    /// handler receives their actions. Use [`crate::WindowsTextAccess::with_ui_controls`]
    /// on the field or group entry point when the window also has editors.
    ///
    /// # Errors
    /// Returns [`ApplicationUiError::TextAccess`] for missing input, incompatible
    /// coordinates, invalid names, control budget or provider errors, as well
    /// as the ordinary errors of [`Self::run`].
    #[cfg(all(windows, feature = "windows-accessibility"))]
    pub fn run_with_accessible_ui(
        self,
        access: crate::WindowsTextAccess,
    ) -> Result<(), ApplicationError> {
        self.run_with_accessible_text_group(
            NativeTextGroup::new(),
            access.with_ui_controls(),
            |_, _, _| Rect::default(),
            |_, _, _| {},
        )
    }

    fn run_field(
        self,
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
        }));
        let paint = Rc::clone(&field);
        self.run_text(
            Single {
                field,
                bounds,
                on_response,
            },
            move |frame| {
                let mut field = paint.borrow_mut();
                field.failure = field.input.draw(frame).err();
            },
            #[cfg(all(windows, feature = "windows-accessibility"))]
            access,
        )
    }

    fn run_text(
        mut self,
        surface: impl TextSurface,
        mut paint: impl FnMut(&mut yuyib_render::RenderFrame<'_>) + 'static,
        #[cfg(all(windows, feature = "windows-accessibility"))] access: Option<
            crate::WindowsTextAccess,
        >,
    ) -> Result<(), ApplicationError> {
        #[cfg(all(windows, feature = "windows-accessibility"))]
        if access.as_ref().is_some_and(|config| config.controls) {
            access::validate_controls(self.retained_ui())
                .map_err(crate::WindowsTextError::Control)?;
        }
        let mut previous = self.on_render.take();
        self.on_render = Some(Box::new(move |frame| {
            if let Some(callback) = &mut previous {
                callback(frame);
            }
            paint(frame);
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
            surface,
            clip: client_clip(PhysicalSize::new(0, 0)),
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
        self.handle_filtered_stroke(key)
    }

    fn text_window_event(&mut self, event: &WindowEvent) -> TextInputResponse {
        self.handle_window_event(event)
    }
}

impl NativeTextInput {
    // Both direct Winit events and standalone hosts use the same filter.
    // Releases must still reach a key pressed before the field took focus.
    pub(super) fn route_stroke(&mut self, key: KeyStroke<'_>) -> (TextInputResponse, bool) {
        use TextInputResponse::Ignored;
        if !self.window_focused {
            return (Ignored, true);
        }
        let owned = self.has_text_focus();
        let mut keys = std::mem::take(&mut self.keys);
        let response = keys.route(key, self.modifiers, self);
        self.keys = keys;
        let Some(response) = response else {
            return (Ignored, key.state.is_pressed());
        };
        let consumed = owned || !matches!(response, Ignored);
        (response, consumed)
    }
}

impl Field {
    fn route(&mut self, event: &WindowEvent) -> (TextInputResponse, bool) {
        if let Some(key) = KeyStroke::from_window_event(event) {
            return self.input.route_stroke(key);
        }
        let response = self.input.handle_window_event(event);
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
struct TextHost<S> {
    // Drop the subclass before the application releases the HWND.
    #[cfg(all(windows, feature = "windows-accessibility"))]
    access: Option<access::Provider>,
    app: ApplicationHost,
    surface: S,
    clip: Rect,
}

struct Single<B, F> {
    field: Rc<RefCell<Field>>,
    bounds: B,
    on_response: F,
}

fn client_clip(size: PhysicalSize<u32>) -> Rect {
    Rect {
        origin: Point::new(0, 0),
        size: Size::new(size.width, size.height),
    }
}

trait TextSurface {
    // A layer-owned editor can open, move or close in update_ui, after routing.
    const LAYER_OWNED: bool = false;
    fn layer_changed(&self, _clip: Rect) -> bool {
        false
    }

    fn resize(&mut self, clip: Rect, scale: f64);
    // Returns (needs redraw and a new snapshot, consumed by the editors).
    fn route(
        &mut self,
        event: &WindowEvent,
        #[cfg(all(windows, feature = "windows-accessibility"))] access: Option<
            &mut access::Provider,
        >,
    ) -> (bool, bool);
    fn sync_ime(&mut self, window: &Window, clip: Rect);
    fn take_failure(&mut self) -> Option<NativeUiTextError>;

    fn resume(&mut self, focused: bool);
    #[cfg(all(windows, feature = "windows-accessibility"))]
    fn snapshot(
        &mut self,
        label: &str,
        clip: Rect,
    ) -> Result<access::WindowSnapshot, access::AccessError>;
    #[cfg(all(windows, feature = "windows-accessibility"))]
    fn action(&mut self, request: access::Request<'_>) -> Result<bool, access::AccessError>;
    #[cfg(all(windows, feature = "windows-accessibility"))]
    fn blur_for_control(&mut self);
    #[cfg(all(windows, feature = "windows-accessibility"))]
    fn editor_stops(&self, clip: Rect) -> Option<access::EditorStops>;
    #[cfg(all(windows, feature = "windows-accessibility"))]
    fn focus_editor(&mut self, index: usize);
}

impl<B, F: FnMut(&TextEditor, TextInputResponse)> Single<B, F> {
    fn respond(&mut self, response: TextInputResponse) -> bool {
        if matches!(response, TextInputResponse::Ignored) {
            return false;
        }
        (self.on_response)(self.field.borrow().input.editor(), response);
        true
    }
}

impl<B: Fn(Size) -> Rect, F: FnMut(&TextEditor, TextInputResponse)> TextSurface for Single<B, F> {
    fn resize(&mut self, clip: Rect, _: f64) {
        if clip.size.width == 0 || clip.size.height == 0 {
            return;
        }
        let bounds = (self.bounds)(clip.size);
        let mut field = self.field.borrow_mut();
        if let Err(error) = field.input.set_bounds(bounds) {
            (self.on_response)(
                field.input.editor(),
                TextInputResponse::LayoutRejected(error),
            );
        }
    }

    fn route(
        &mut self,
        event: &WindowEvent,
        #[cfg(all(windows, feature = "windows-accessibility"))] access: Option<
            &mut access::Provider,
        >,
    ) -> (bool, bool) {
        #[cfg(all(windows, feature = "windows-accessibility"))]
        if let Some(provider) = access {
            let (response, consumed) = provider.route_native(&self.field, event);
            return (self.respond(response), consumed);
        }
        let (response, consumed) = self.field.borrow_mut().route(event);
        (self.respond(response), consumed)
    }

    fn sync_ime(&mut self, window: &Window, clip: Rect) {
        self.field.borrow_mut().input.sync_ime(window, clip);
    }

    fn take_failure(&mut self) -> Option<NativeUiTextError> {
        self.field.borrow_mut().failure.take()
    }

    fn resume(&mut self, focused: bool) {
        let mut field = self.field.borrow_mut();
        field.input.keys.reset();
        field.input.window_focused = focused;
    }

    #[cfg(all(windows, feature = "windows-accessibility"))]
    fn snapshot(
        &mut self,
        label: &str,
        clip: Rect,
    ) -> Result<access::WindowSnapshot, access::AccessError> {
        self.field
            .borrow()
            .input
            .access_snapshot(label, clip)
            .map(Into::into)
    }

    #[cfg(all(windows, feature = "windows-accessibility"))]
    fn action(&mut self, request: access::Request<'_>) -> Result<bool, access::AccessError> {
        let response = request.apply(&mut self.field.borrow_mut())?;
        Ok(self.respond(response))
    }

    #[cfg(all(windows, feature = "windows-accessibility"))]
    fn blur_for_control(&mut self) {
        if self.field.borrow().input.has_text_focus() {
            let mut field = self.field.borrow_mut();
            let response = field.input.set_focused(false);
            drop(field);
            self.respond(response);
        }
    }

    #[cfg(all(windows, feature = "windows-accessibility"))]
    fn editor_stops(&self, clip: Rect) -> Option<access::EditorStops> {
        use super::accessibility::physical;
        let field = self.field.borrow();
        let input = &field.input;
        input.window_focused.then(|| access::EditorStops {
            current: input.has_text_focus().then_some(0),
            next: (!physical(input.content())
                .intersect(physical(clip))
                .is_empty())
            .then_some(0),
            modifiers: input.modifiers,
        })
    }

    #[cfg(all(windows, feature = "windows-accessibility"))]
    fn focus_editor(&mut self, _index: usize) {
        let response = self.field.borrow_mut().input.set_focused(true);
        self.respond(response);
    }
}

impl<S: TextSurface> TextHost<S> {
    fn resize(&mut self, size: PhysicalSize<u32>, scale: f64) {
        self.clip = client_clip(size);
        self.surface.resize(self.clip, scale);
    }

    fn sync_field(&mut self, _events: &ActiveEventLoop) {
        let Some(window) = &self.app.window else {
            return;
        };
        self.surface.sync_ime(window.raw(), self.clip);
        #[cfg(all(windows, feature = "windows-accessibility"))]
        if let Some(access) = &mut self.access
            && let Err(error) = access.publish(
                &mut self.surface,
                self.clip,
                self.app.application.retained_ui_mut(),
            )
        {
            self.app.fail(_events, ApplicationError::Ui(error));
        }
    }

    fn redraw(&self) {
        if let Some(window) = &self.app.window {
            window.request_redraw();
        }
    }
}

impl NativeTextInput {
    /// Synchronizes the field's focus, cancellation and candidate position
    /// with its Winit window. Only one editor may drive the window IME at
    /// a time. Disable IME on the old owner before switching. Low-level hosts call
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

impl<S: TextSurface> ApplicationHandler for TextHost<S> {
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
            self.surface.resume(window.raw().has_focus());
            self.resize(window.physical_size(), window.raw().scale_factor());
            self.sync_field(events);
        }
    }

    #[cfg(all(windows, feature = "windows-accessibility"))]
    fn suspended(&mut self, events: &ActiveEventLoop) {
        if self.access.is_none() || self.app.window.is_none() || events.exiting() {
            return;
        }
        if self
            .surface
            .route(&WindowEvent::Focused(false), self.access.as_mut())
            .0
        {
            self.redraw();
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
            WindowEvent::Resized(size) => self.resize(*size, window.raw().scale_factor()),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.resize(window.physical_size(), *scale_factor)
            }
            WindowEvent::Destroyed => {
                events.exit();
                return;
            }
            _ => {}
        }
        #[cfg(all(windows, feature = "windows-accessibility"))]
        if let Some(key) = KeyStroke::from_window_event(&event) {
            match self.route_navigation(key) {
                Ok(true) => {
                    self.redraw();
                    self.sync_field(events);
                    return;
                }
                Err(error) => {
                    self.app.fail(events, ApplicationError::Ui(error));
                    return;
                }
                Ok(false) => {}
            }
        }
        let (updated, consumed) = self.surface.route(
            &event,
            #[cfg(all(windows, feature = "windows-accessibility"))]
            self.access.as_mut(),
        );
        if updated {
            self.redraw();
        }
        let scale_changed = matches!(event, WindowEvent::ScaleFactorChanged { .. });
        if !S::LAYER_OWNED
            && !scale_changed
            && (updated
                || matches!(
                    event,
                    WindowEvent::Ime(_) | WindowEvent::Focused(_) | WindowEvent::Resized(_)
                ))
        {
            self.sync_field(events);
        }
        if !consumed && !events.exiting() {
            self.app.window_event(events, id, event);
        }
        // ApplicationUi first applies the Winit DPI policy. Publish editors
        // and retained controls together using that same scale.
        if !events.exiting() && (scale_changed || self.surface.layer_changed(self.clip)) {
            self.sync_field(events);
        }
        #[cfg(all(windows, feature = "windows-accessibility"))]
        self.refresh_controls(events);
        if let Some(error) = self.surface.take_failure() {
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
        self.refresh_controls(events);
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
