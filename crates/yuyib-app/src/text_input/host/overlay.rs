use std::{cell::RefCell, ops::Range, rc::Rc};

use yuyib_platform::winit::{event::WindowEvent, window::Window};
use yuyib_ui::Rect;
use yuyib_ui_text::TextSelection;

#[cfg(all(windows, feature = "windows-accessibility"))]
use super::access;
use super::{NativeTextInput, TextInputResponse, TextSurface};
use crate::{
    Application, ApplicationError, NativeUiTextError, text_input::accessibility::physical,
};

/// One optional text field owned and drawn by an application UI layer.
///
/// The layer routes ordinary events to [`NativeTextInput::handle_window_event`],
/// updates physical bounds and draws the field after the rest of the UI.
/// Share the same session with [`Application::run_with_text_overlay`]. The
/// host observes it after the layer returns, including after a redraw.
///
/// ```
/// use yuyib_app::{NativeTextInput, NativeTextOverlay, TextInputResponse};
///
/// struct Session {
///     field: Option<NativeTextInput>,
///     generation: u64,
///     visible: bool,
///     query: String,
/// }
///
/// impl NativeTextOverlay for Session {
///     fn active_input(&mut self) -> Option<(u64, &str, &mut NativeTextInput)> {
///         if !self.visible {
///             return None;
///         }
///         Some((self.generation, "Поиск", self.field.as_mut()?))
///     }
///
///     fn on_text_response(&mut self, response: TextInputResponse) {
///         if matches!(response, TextInputResponse::Updated)
///             && let Some(field) = &self.field
///         {
///             self.query = field.editor().text().to_owned();
///         }
///     }
/// }
/// ```
pub trait NativeTextOverlay {
    /// Returns the instance number, spoken name and live editor. Change the
    /// number on every replacement, even for an identical value and name.
    /// Keep it stable while editing or reflowing. Return `None` when hidden
    /// or covered by a modal. Include visible unfocused fields for UIA Focus.
    /// This is a query and can run several times during a single event.
    fn active_input(&mut self) -> Option<(u64, &str, &mut NativeTextInput)>;

    /// Handles responses from assistive actions, including a blur when a
    /// retained control takes focus. May close or replace the field. Ordinary
    /// window events still report their responses directly to the layer.
    fn on_text_response(&mut self, response: TextInputResponse);
}

impl Application {
    /// Runs a layer-owned editor with native IME and candidate placement.
    /// Pass a clone of the layer's `Rc`. Leave event routing, Tab traversal,
    /// sizing and drawing in the layer and request a redraw for external changes.
    ///
    /// # Errors
    /// Returns the same lifecycle and rendering failures as [`Self::run`].
    pub fn run_with_text_overlay<T: NativeTextOverlay>(
        self,
        session: Rc<RefCell<T>>,
    ) -> Result<(), ApplicationError> {
        self.run_text(
            Overlay::new(session),
            |_| {},
            #[cfg(all(windows, feature = "windows-accessibility"))]
            None,
        )
    }

    /// Runs [`Self::run_with_text_overlay`] with the retained UI controls and
    /// one named editor on the same Windows UI Automation provider. The editor
    /// uses `AutomationId` `overlay`. When a grapheme exceeds `AccessKit`'s 255-byte
    /// limit, only the editor leaves the tree until its display is representable.
    /// Local input remains available. Requires `windows-accessibility`.
    ///
    /// # Errors
    /// Returns application errors and [`crate::ApplicationUiError::TextAccess`]
    /// for missing UI input, invalid names, geometry or provider errors.
    #[cfg(all(windows, feature = "windows-accessibility"))]
    pub fn run_with_accessible_text_overlay<T: NativeTextOverlay>(
        self,
        session: Rc<RefCell<T>>,
        access: crate::WindowsTextAccess,
    ) -> Result<(), ApplicationError> {
        access::WindowSnapshot::new(&access.label).map_err(crate::WindowsTextError::Snapshot)?;
        self.run_text(
            Overlay::new(session),
            |_| {},
            Some(access.with_ui_controls()),
        )
    }
}

// Observe geometry and selection without copying the editor, history or text.
#[derive(PartialEq)]
struct View {
    id: u64,
    clip: Rect,
    bounds: Rect,
    metrics: [f32; 2],
    scroll: [f32; 2],
    ime_allowed: bool,
    selection: Option<TextSelection>,
    marked: Option<Range<usize>>,
}

impl View {
    fn new(id: u64, input: &NativeTextInput, clip: Rect) -> Self {
        let config = &input.text.config;
        Self {
            id,
            clip,
            bounds: input.bounds,
            metrics: [config.font_size, config.line_height],
            scroll: input.scroll,
            ime_allowed: input.window_focused && input.editor().is_focused(),
            selection: input.editor().display_selection(),
            marked: input.editor().marked_range(),
        }
    }
}

fn visible<T: NativeTextOverlay>(
    session: &mut T,
    clip: Rect,
) -> Option<(u64, &str, &mut NativeTextInput)> {
    session.active_input().filter(|(_, _, input)| {
        !physical(input.content())
            .intersect(physical(clip))
            .is_empty()
    })
}

pub(super) struct Overlay<T> {
    session: Rc<RefCell<T>>,
    view: Option<View>,
    window_focused: bool,
    refresh: bool,
    #[cfg(all(windows, feature = "windows-accessibility"))]
    access: Option<access::OverlayAccess>,
}

impl<T: NativeTextOverlay> Overlay<T> {
    pub(super) fn new(session: Rc<RefCell<T>>) -> Self {
        Self {
            session,
            view: None,
            window_focused: false,
            refresh: false,
            #[cfg(all(windows, feature = "windows-accessibility"))]
            access: None,
        }
    }

    // Return whether the window must release its previous IME owner first.
    // Do this even if that editor has already been dropped by the layer.
    fn update_owner(&mut self, clip: Rect) -> bool {
        self.refresh = false;
        let mut session = self.session.borrow_mut();
        let old = self.view.take();
        let Some((id, _, input)) = visible(&mut *session, clip) else {
            return old.is_some_and(|view| view.ime_allowed);
        };
        let switched = old.as_ref().is_none_or(|view| view.id != id);
        if switched {
            // A modal can hide and then restore the very same editor. Its
            // previous IME request and any uncommitted preview have expired.
            if input.ime_requested {
                input.cancel_preedit();
            }
            input.ime_requested = false;
            input.ime_enabled = false;
            input.keys.reset();
            input.dragging = false;
            input.pointer = None;
        }
        input.window_focused = self.window_focused;
        self.view = Some(View::new(id, input, clip));
        switched && old.is_some_and(|view| view.ime_allowed)
    }
}

impl<T: NativeTextOverlay> TextSurface for Overlay<T> {
    const LAYER_OWNED: bool = true;

    fn resize(&mut self, _: Rect, _: f64) {}

    fn route(
        &mut self,
        event: &WindowEvent,
        #[cfg(all(windows, feature = "windows-accessibility"))] _: Option<&mut access::Provider>,
    ) -> (bool, bool) {
        if let WindowEvent::Focused(focused) = event {
            self.window_focused = *focused;
        }
        // Identical displayed bytes can still belong to a different edit or
        // IME session. Leave the actual dispatch to the application layer.
        self.refresh = matches!(event, WindowEvent::Focused(_) | WindowEvent::Ime(_))
            || matches!(event, WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed());
        (false, false)
    }

    fn layer_changed(&self, clip: Rect) -> bool {
        let mut session = self.session.borrow_mut();
        let Some((id, label, input)) = visible(&mut *session, clip) else {
            return self.view.is_some();
        };
        #[cfg(not(all(windows, feature = "windows-accessibility")))]
        let _ = label;
        #[cfg(all(windows, feature = "windows-accessibility"))]
        if let Some(access) = &self.access
            && access.changed(id, label, input)
        {
            return true;
        }
        self.refresh || input.reset_ime || self.view.as_ref() != Some(&View::new(id, input, clip))
    }

    fn sync_ime(&mut self, window: &Window, clip: Rect) {
        if self.update_owner(clip) {
            window.set_ime_allowed(false);
        }
        if let Some(view) = &self.view
            && let Some((id, _, input)) = self.session.borrow_mut().active_input()
            && id == view.id
        {
            input.sync_ime(window, clip);
        }
    }

    fn take_failure(&mut self) -> Option<NativeUiTextError> {
        None
    }

    fn resume(&mut self, focused: bool) {
        self.window_focused = focused;
    }

    #[cfg(all(windows, feature = "windows-accessibility"))]
    fn snapshot(
        &mut self,
        label: &str,
        clip: Rect,
    ) -> Result<access::WindowSnapshot, access::AccessError> {
        self.access.get_or_insert_default().snapshot(
            label,
            clip,
            visible(&mut *self.session.borrow_mut(), clip),
        )
    }

    #[cfg(all(windows, feature = "windows-accessibility"))]
    fn action(&mut self, request: access::Request<'_>) -> Result<bool, access::AccessError> {
        let access = self
            .access
            .as_ref()
            .ok_or(access::AccessError::StaleSnapshot)?;
        access.apply(&mut *self.session.borrow_mut(), &request)
    }

    #[cfg(all(windows, feature = "windows-accessibility"))]
    fn blur_for_control(&mut self) {
        let mut session = self.session.borrow_mut();
        if let Some((_, _, input)) = session.active_input() {
            let response = input.set_focused(false);
            if !matches!(response, TextInputResponse::Ignored) {
                session.on_text_response(response);
            }
        }
    }

    // Keyboard traversal belongs to the layer, including modified Tab.
    #[cfg(all(windows, feature = "windows-accessibility"))]
    fn editor_stops(&self, _: Rect) -> Option<access::EditorStops> {
        None
    }

    #[cfg(all(windows, feature = "windows-accessibility"))]
    fn focus_editor(&mut self, _: usize) {}
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::text_input::tests::{bounds, input};
    use yuyib_platform::winit::event::Ime;

    struct Session(Option<NativeTextInput>);

    impl NativeTextOverlay for Session {
        fn active_input(&mut self) -> Option<(u64, &str, &mut NativeTextInput)> {
            Some((1, "Поиск", self.0.as_mut()?))
        }

        fn on_text_response(&mut self, _: TextInputResponse) {
            panic!("native edits belong to the layer");
        }
    }

    #[test]
    fn closing_releases_ime_once_and_reopening_discards_the_old_composition() {
        let session = Rc::new(RefCell::new(Session(None)));
        let mut surface = Overlay::new(Rc::clone(&session));
        surface.resume(true);
        let clip = bounds();
        assert!(!surface.layer_changed(clip));
        session.borrow_mut().0 = Some(input("a", Default::default(), Default::default()));
        assert!(surface.layer_changed(clip));
        assert!(!surface.update_owner(clip));
        assert!(!surface.layer_changed(clip));

        let mut field = session.borrow_mut().0.take().unwrap();
        field.ime_requested = true;
        field.handle_window_event(&WindowEvent::Ime(Ime::Enabled));
        field.handle_window_event(&WindowEvent::Ime(Ime::Preedit("字".into(), None)));
        assert_eq!(field.editor().display_text(), "a字");
        assert!(surface.layer_changed(clip));
        assert!(surface.update_owner(clip));
        assert!(!surface.update_owner(clip));

        session.borrow_mut().0 = Some(field);
        assert!(!surface.update_owner(clip));
        assert!(!surface.layer_changed(clip));
        let session = session.borrow();
        let field = session.0.as_ref().unwrap();
        assert!(field.editor().is_focused());
        assert_eq!(field.editor().display_text(), "a");
        assert!(!field.ime_requested && !field.ime_enabled);
    }
}
