use std::{ops::ControlFlow, sync::Arc};

use yuyib_platform::{
    Window as PlatformWindow,
    winit::{application::ApplicationHandler, event::WindowEvent, event_loop::EventLoopProxy},
};
use yuyib_render::RendererState;
pub(super) use yuyib_ui_text::accessibility::{AccessError, WindowSnapshot};
use yuyib_ui_text::{
    TextEditError,
    accessibility::{
        TextSnapshot,
        accesskit::{Action, ActionRequest},
        windows::{QUEUE_CAPACITY, WindowRequest, WindowsTextAdapter},
    },
};

use super::{
    ActiveEventLoop, Field, NativeTextInput, Rect, RefCell, TextHost, TextInputResponse,
    TextSurface,
};
use crate::{
    ApplicationError, ApplicationUi, ApplicationUiError, UiAccessError, WindowsTextAccess,
    WindowsTextError,
};

mod controls;
pub(super) use controls::{EditorStops, validate_controls};
pub(in crate::text_input) mod group;
mod overlay;
pub(super) use overlay::OverlayAccess;
#[cfg(test)]
mod tests;

pub(super) fn validate_initial(input: &NativeTextInput, label: &str) -> Result<(), AccessError> {
    input.access_snapshot(label, input.bounds)?;
    // A caller can supply a session already in progress. Both IME dismissal
    // and Escape must still be representable after the provider is attached.
    let editor = input.editor();
    if editor.marked_range().is_some() {
        let mut committed = editor.clone();
        committed.cancel_preedit();
        committed.check_accessible_graphemes()?;
    }
    if editor.original_text().is_some_and(|s| s != editor.text()) {
        let mut original = editor.clone();
        original.cancel_edit();
        original.check_accessible_graphemes()?;
    }
    Ok(())
}

pub(super) struct Provider {
    config: WindowsTextAccess,
    proxy: EventLoopProxy<()>,
    adapter: Option<WindowsTextAdapter>,
    controls: Option<controls::Controls>,
    redraw: bool,
}

impl Provider {
    pub(super) fn new(mut config: WindowsTextAccess, proxy: EventLoopProxy<()>) -> Self {
        Self {
            controls: config
                .controls
                .then(|| controls::Controls::new(std::mem::take(&mut config.list_labels))),
            config,
            proxy,
            adapter: None,
            redraw: false,
        }
    }

    pub(super) fn hidden(&self) -> bool {
        self.config.hidden.is_some()
    }

    fn reject(&mut self, error: WindowsTextError) {
        if let Some(callback) = &mut self.config.rejected {
            callback(error);
        }
    }

    pub(super) fn route_native(
        &mut self,
        field: &RefCell<Field>,
        event: &WindowEvent,
    ) -> (TextInputResponse, bool) {
        let result = field.borrow_mut().route_accessible(event);
        match result {
            Ok(response) => response,
            Err(error) => {
                self.reject(WindowsTextError::Action(error));
                (TextInputResponse::Ignored, true)
            }
        }
    }

    fn snapshot(
        &mut self,
        surface: &mut impl TextSurface,
        clip: Rect,
        ui: Option<&mut ApplicationUi>,
    ) -> Result<WindowSnapshot, ApplicationUiError> {
        let mut snapshot = surface
            .snapshot(&self.config.label, clip)
            .map_err(WindowsTextError::Snapshot)?;
        if let Some(controls) = &mut self.controls {
            controls.append(ui.ok_or(UiAccessError::MissingUi)?, clip, &mut snapshot)?;
        }
        Ok(snapshot)
    }

    fn attach(
        &mut self,
        window: &PlatformWindow,
        surface: &mut impl TextSurface,
        clip: Rect,
        ui: Option<&mut ApplicationUi>,
    ) -> Result<(), ApplicationUiError> {
        let initial = self.snapshot(surface, clip, ui)?;
        let proxy = self.proxy.clone();
        let adapter = WindowsTextAdapter::attach(Arc::clone(window.raw()), initial, move || {
            let _ = proxy.send_event(());
        })
        .map_err(WindowsTextError::Attach)?;
        self.adapter = Some(adapter);
        self.redraw = self.hidden();
        Ok(())
    }

    pub(super) fn publish(
        &mut self,
        surface: &mut impl TextSurface,
        clip: Rect,
        ui: Option<&mut ApplicationUi>,
    ) -> Result<(), ApplicationUiError> {
        if self.adapter.is_none() {
            return Ok(());
        }
        let snapshot = self.snapshot(surface, clip, ui)?;
        if let Some(adapter) = &mut self.adapter {
            // Raising UIA events can re-enter native code. Release the field borrow first.
            adapter.publish(snapshot);
            self.redraw = self.hidden();
        }
        Ok(())
    }

    fn poll_hidden(&mut self, events: &ActiveEventLoop) -> Result<(), WindowsTextError> {
        if let (Some(poll), Some(adapter)) = (&mut self.config.hidden, &self.adapter) {
            let window = adapter.window();
            if window.is_visible() != Some(false) || window.has_focus() {
                return Err(WindowsTextError::Activated);
            }
            let next = poll(window);
            if window.is_visible() != Some(false) || window.has_focus() {
                return Err(WindowsTextError::Activated);
            }
            match next {
                ControlFlow::Continue(delay) => events.set_control_flow(
                    yuyib_platform::winit::event_loop::ControlFlow::wait_duration(delay),
                ),
                ControlFlow::Break(()) => events.exit(),
            }
        }
        Ok(())
    }
}

impl Field {
    fn route_accessible(
        &mut self,
        event: &WindowEvent,
    ) -> Result<(TextInputResponse, bool), AccessError> {
        use yuyib_platform::winit::event::Ime;
        let may_edit = matches!(event, WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed())
            || matches!(event, WindowEvent::Ime(Ime::Commit(_) | Ime::Preedit(_, _)));
        self.checked_edit(may_edit, |field| field.route(event))
    }

    fn checked_edit(
        &mut self,
        may_edit: bool,
        route: impl FnOnce(&mut Self) -> (TextInputResponse, bool),
    ) -> Result<(TextInputResponse, bool), AccessError> {
        if !may_edit || self.input.editor().limits().max_bytes <= usize::from(u8::MAX) {
            return Ok(route(self));
        }
        // Deleting a separator can join two clusters. Check the staged value
        // before any clipboard write, even if the operation shortens the text.
        self.input.access_check = Some(Ok(()));
        let response = route(self);
        if let Some(check) = self.input.access_check.take() {
            check?;
        }
        Ok(response)
    }
}

fn action(
    input: &mut NativeTextInput,
    snapshot: &TextSnapshot,
    request: &ActionRequest,
    hidden: bool,
    has_focus: bool,
) -> Result<TextInputResponse, AccessError> {
    if hidden {
        // The synthetic document may have a logical selection while its HWND
        // is inactive. Never manufacture a focus event or let UIA start a session.
        if has_focus
            || !input.editor().is_focused()
            || !matches!(
                request.action,
                Action::SetValue | Action::ReplaceSelectedText | Action::SetTextSelection
            )
        {
            return Err(AccessError::Edit(TextEditError::Unfocused));
        }
        return input.apply_access_action(snapshot, request);
    }
    if !has_focus {
        return Err(AccessError::Edit(TextEditError::Unfocused));
    }
    input.handle_access_action(snapshot, request)
}

pub(super) struct Request<'a> {
    snapshot: &'a Arc<TextSnapshot>,
    request: &'a ActionRequest,
    hidden: bool,
    has_focus: bool,
}

impl Request<'_> {
    pub(super) fn apply(&self, field: &mut Field) -> Result<TextInputResponse, AccessError> {
        action(
            &mut field.input,
            self.snapshot,
            self.request,
            self.hidden,
            self.has_focus,
        )
    }
}

impl<S: TextSurface> TextHost<S> {
    pub(super) fn route_navigation(
        &mut self,
        key: yuyib_input::KeyStroke<'_>,
    ) -> Result<bool, ApplicationUiError> {
        let Some(controls) = self
            .access
            .as_ref()
            .filter(|provider| !provider.hidden())
            .and_then(|provider| provider.controls.as_ref())
        else {
            return Ok(false);
        };
        let Some(ui) = self.app.application.retained_ui_mut() else {
            return Ok(false);
        };
        controls.navigate(&mut self.surface, ui, self.clip, key)
    }

    pub(super) fn refresh_controls(&mut self, events: &ActiveEventLoop) {
        if !events.exiting()
            && let Some(provider) = &self.access
            && provider.adapter.is_some()
            && let Some(controls) = &provider.controls
            && let Some(ui) = self.app.application.retained_ui()
            && controls.changed(ui, self.clip.size)
        {
            self.sync_field(events);
        }
    }

    pub(super) fn idle_hidden(&mut self, events: &ActiveEventLoop) {
        // A hidden HWND need not receive WM_PAINT. Coalesce pending edits into
        // one frame. After a resize the first draw only reconfigures WGPU.
        if let Some(access) = &mut self.access
            && std::mem::take(&mut access.redraw)
            && let Some(window) = &self.app.window
        {
            let id = window.raw().id();
            let resize = self
                .app
                .renderer
                .as_ref()
                .is_some_and(|r| r.state() == RendererState::Recovering);
            self.window_event(events, id, WindowEvent::RedrawRequested);
            if resize && !events.exiting() {
                self.window_event(events, id, WindowEvent::RedrawRequested);
            }
        }
        if !events.exiting()
            && let Some(access) = &mut self.access
            && let Err(error) = access.poll_hidden(events)
        {
            self.app.fail(events, error.into());
        }
    }

    pub(super) fn resume_access(&mut self, events: &ActiveEventLoop) {
        self.app.resume_with(events, PlatformWindow::create_hidden);
        let Some(window) = self.app.window.clone() else {
            return;
        };
        self.resize(window.physical_size(), window.raw().scale_factor());
        self.surface.resume(window.raw().has_focus());
        let Some(access) = &mut self.access else {
            return;
        };
        if access.adapter.is_some() {
            self.sync_field(events);
            return;
        }
        if let Err(error) = access.attach(
            &window,
            &mut self.surface,
            self.clip,
            self.app.application.retained_ui_mut(),
        ) {
            self.app.fail(events, ApplicationError::Ui(error));
            return;
        }
        if !access.hidden() {
            if let Some(fullscreen) = self.app.application.window.attributes().fullscreen {
                window.raw().set_fullscreen(Some(fullscreen));
            }
            window.raw().set_visible(true);
            window.request_redraw();
        }
        self.surface.sync_ime(window.raw(), self.clip);
    }

    pub(super) fn dispatch_access(&mut self, events: &ActiveEventLoop) {
        // A shared session may also change between a redraw and a queued
        // assistive action. Retire the old publication before dequeueing it.
        if self.surface.layer_changed(self.clip) {
            self.sync_field(events);
        }
        self.refresh_controls(events);
        if events.exiting() {
            return;
        }
        if let Some(provider) = &mut self.access
            && let Some(adapter) = &provider.adapter
        {
            let dropped = adapter.take_dropped();
            if dropped != 0 {
                provider.reject(WindowsTextError::Dropped(dropped));
            }
        }
        for _ in 0..QUEUE_CAPACITY {
            let Some(provider) = &mut self.access else {
                break;
            };
            let Some(adapter) = &provider.adapter else {
                break;
            };
            let request = match adapter.next_window_request() {
                Ok(Some(request)) => request,
                Ok(None) => break,
                Err(error) => {
                    provider.reject(WindowsTextError::Action(error));
                    continue;
                }
            };
            let hidden = provider.hidden();
            let has_focus = adapter.window().has_focus();
            let result = match request {
                WindowRequest::Text(snapshot, request) => self
                    .surface
                    .action(Request {
                        snapshot: &snapshot,
                        request: &request,
                        hidden,
                        has_focus,
                    })
                    .map_err(WindowsTextError::Action)
                    .map_err(ApplicationUiError::from),
                WindowRequest::Control(request) => {
                    let (Some(controls), Some(ui)) =
                        (&provider.controls, self.app.application.retained_ui_mut())
                    else {
                        provider.reject(WindowsTextError::Control(UiAccessError::MissingUi));
                        continue;
                    };
                    controls.apply(
                        ui,
                        &mut self.surface,
                        self.clip.size,
                        &request,
                        hidden,
                        has_focus,
                    )
                }
            };
            match result {
                Err(ApplicationUiError::TextAccess(error)) => provider.reject(error),
                Err(error) => {
                    self.app.fail(events, ApplicationError::Ui(error));
                    break;
                }
                Ok(false) => {}
                Ok(true) => {
                    self.redraw();
                    self.sync_field(events);
                }
            }
            if events.exiting() {
                break;
            }
        }
    }
}
