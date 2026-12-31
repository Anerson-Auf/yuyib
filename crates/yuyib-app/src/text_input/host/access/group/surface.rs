use std::{cell::RefCell, rc::Rc};

use yuyib_platform::winit::{event::WindowEvent, window::Window};
use yuyib_ui::{Rect, Size};
use yuyib_ui_text::accessibility::{AccessError, WindowSnapshot};

use super::super::{Provider, Request, TextSurface};
use super::{NativeTextGroup, Replies, TextInputResponse};
use crate::{
    Application, ApplicationError, NativeUiTextError, WindowsTextAccess, WindowsTextError,
};

impl Application {
    /// Runs one named group of editable controls on the application HWND.
    /// Requires `windows-accessibility`. Use [`WindowsTextAccess::with_ui_controls`]
    /// to include the active retained UI alongside these editors.
    ///
    /// `bounds` receives the stable key, physical client size and current DPI
    /// scale at startup and on resize or scale changes. Return physical pixels.
    /// Fields draw in registration order. A click chooses the topmost field.
    /// Tab and Shift+Tab skip hidden, clipped and disabled entries. With
    /// [`WindowsTextAccess::with_ui_controls`], retained controls follow
    /// the editors in the same traversal order.
    ///
    /// `on_response` can inspect the group or change its membership, focus
    /// and visibility. Changes are published together after the event. The
    /// callback runs on the window thread and must not block.
    ///
    /// # Errors
    /// Returns the lifecycle, rendering and provider errors of
    /// [`Self::run_with_accessible_text_input`]. Refused assistive actions
    /// use [`WindowsTextAccess::on_rejected`].
    pub fn run_with_accessible_text_group(
        self,
        mut group: NativeTextGroup,
        access: WindowsTextAccess,
        bounds: impl Fn(&str, Size, f64) -> Rect,
        on_response: impl FnMut(&mut NativeTextGroup, &str, TextInputResponse),
    ) -> Result<(), ApplicationError> {
        WindowSnapshot::new(&access.label).map_err(WindowsTextError::Snapshot)?;
        group.hidden_window = access.hidden.is_some();
        let group = Rc::new(RefCell::new(group));
        let paint = Rc::clone(&group);
        self.run_text(
            GroupSurface {
                group,
                bounds,
                on_response,
            },
            move |frame| paint.borrow_mut().draw(frame),
            Some(access),
        )
    }
}

impl NativeTextGroup {
    pub(super) fn draw(&mut self, frame: &mut yuyib_render::RenderFrame<'_>) {
        for entry in &mut self.entries {
            if entry.visible(self.clip)
                && let Err(error) = entry.field.input.draw(frame)
            {
                entry.field.failure = Some(error);
                break;
            }
        }
    }
}

pub(super) struct GroupSurface<B, F> {
    pub(super) group: Rc<RefCell<NativeTextGroup>>,
    pub(super) bounds: B,
    pub(super) on_response: F,
}

impl<B, F: FnMut(&mut NativeTextGroup, &str, TextInputResponse)> GroupSurface<B, F> {
    fn notify(&mut self, replies: Replies) -> bool {
        if replies.is_empty() {
            return false;
        }
        let mut group = self.group.borrow_mut();
        for (instance, response) in replies {
            // A blur callback may remove, replace or hide the incoming owner.
            let Some(entry) = group.entries.iter().find(|e| e.instance == instance) else {
                continue;
            };
            if matches!(response, TextInputResponse::Updated)
                && !entry.field.input.editor().is_focused()
            {
                continue;
            }
            let key = entry.key.clone();
            (self.on_response)(&mut group, &key, response);
        }
        true
    }
}

impl<B, F> TextSurface for GroupSurface<B, F>
where
    B: Fn(&str, Size, f64) -> Rect,
    F: FnMut(&mut NativeTextGroup, &str, TextInputResponse),
{
    fn resize(&mut self, clip: Rect, scale: f64) {
        let mut replies = Replies::new();
        {
            let mut group = self.group.borrow_mut();
            group.clip = Some(clip);
            for entry in &mut group.entries {
                entry.snapshot = None;
                if clip.size.width == 0 || clip.size.height == 0 {
                    continue;
                }
                let bounds = (self.bounds)(&entry.key, clip.size, scale);
                if let Err(error) = entry.field.input.set_bounds(bounds) {
                    replies.push((entry.instance, TextInputResponse::LayoutRejected(error)));
                }
            }
            if let Some(i) = group.active()
                && !group.entries[i].enabled(Some(clip))
            {
                group.leave(i);
                replies.push((group.entries[i].instance, TextInputResponse::Blurred));
            }
        }
        self.notify(replies);
    }

    fn route(&mut self, event: &WindowEvent, access: Option<&mut Provider>) -> (bool, bool) {
        let mut replies = Replies::new();
        let consumed = match self.group.borrow_mut().route(event, &mut replies) {
            Ok(consumed) => consumed,
            Err(error) => {
                if let Some(provider) = access {
                    provider.reject(WindowsTextError::Action(error));
                }
                true
            }
        };
        (self.notify(replies), consumed)
    }

    fn sync_ime(&mut self, window: &Window, clip: Rect) {
        let mut group = self.group.borrow_mut();
        if std::mem::take(&mut group.reset_ime) {
            window.set_ime_allowed(false);
        }
        if let Some(i) = group.active() {
            group.entries[i].field.input.sync_ime(window, clip);
        }
    }

    fn take_failure(&mut self) -> Option<NativeUiTextError> {
        self.group
            .borrow_mut()
            .entries
            .iter_mut()
            .find_map(|e| e.field.failure.take())
    }

    fn resume(&mut self, focused: bool) {
        let mut group = self.group.borrow_mut();
        if group.window_focused != focused {
            group.invalidate_window();
        }
        group.window_focused = focused;
        for entry in &mut group.entries {
            entry.field.input.window_focused = focused;
        }
    }

    fn snapshot(&mut self, label: &str, clip: Rect) -> Result<WindowSnapshot, AccessError> {
        self.group.borrow_mut().snapshot(label, clip)
    }

    fn action(&mut self, request: Request<'_>) -> Result<bool, AccessError> {
        let mut replies = Replies::new();
        self.group.borrow_mut().apply(request, &mut replies)?;
        Ok(self.notify(replies))
    }

    fn blur_for_control(&mut self) {
        let mut replies = Replies::new();
        self.group.borrow_mut().switch(None, &mut replies);
        self.notify(replies);
    }

    fn editor_stops(&self, _clip: Rect) -> Option<super::super::EditorStops> {
        let group = self.group.borrow();
        group.window_focused.then(|| super::super::EditorStops {
            current: group.active(),
            next: group.step(group.modifiers.shift_key()),
            modifiers: group.modifiers,
        })
    }

    fn focus_editor(&mut self, index: usize) {
        let mut replies = Replies::new();
        self.group.borrow_mut().switch(Some(index), &mut replies);
        self.notify(replies);
    }
}
