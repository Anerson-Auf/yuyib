use std::sync::Arc;

use yuyib_input::KeyStroke;
use yuyib_platform::winit::{
    event::{ElementState, MouseButton, WindowEvent},
    keyboard::{KeyCode, PhysicalKey},
};
use yuyib_ui::Point;
use yuyib_ui_text::{
    TextEditError,
    accessibility::{AccessError, accesskit::Action},
};

use super::super::Request;
use super::{NativeTextGroup, Replies, TextInputResponse};

impl NativeTextGroup {
    fn record(&mut self, i: usize, response: TextInputResponse, replies: &mut Replies) {
        if matches!(response, TextInputResponse::Ignored) {
            return;
        }
        if matches!(
            response,
            TextInputResponse::Submitted
                | TextInputResponse::Cancelled
                | TextInputResponse::Blurred
        ) {
            self.leave(i);
        }
        let entry = &mut self.entries[i];
        // Leaving already invalidates the snapshot. Copies and rejected
        // transfers keep queued actions valid for the unchanged selection.
        if matches!(response, TextInputResponse::Updated) {
            entry.snapshot = None;
        }
        replies.push((entry.instance, response));
    }

    pub(super) fn switch(&mut self, next: Option<usize>, replies: &mut Replies) {
        let old = self.active();
        if old == next {
            return;
        }
        if let Some(i) = old {
            self.leave(i);
            replies.push((self.entries[i].instance, TextInputResponse::Blurred));
        }
        if let Some(i) = next {
            let response = self.entries[i].field.input.set_focused(true);
            self.record(i, response, replies);
        }
    }

    pub(super) fn step(&self, reverse: bool) -> Option<usize> {
        let count = self.entries.len();
        if count == 0 {
            return None;
        }
        let current = self.active().unwrap_or(if reverse { 0 } else { count - 1 });
        (1..=count)
            .map(|n| if reverse { current + count - n } else { current + n } % count)
            .find(|&i| self.entries[i].enabled(self.clip))
    }

    pub(super) fn key(
        &mut self,
        key: KeyStroke<'_>,
        replies: &mut Replies,
    ) -> Result<bool, AccessError> {
        if !self.window_focused {
            return Ok(true);
        }
        if key.key == PhysicalKey::Code(KeyCode::Tab)
            && !self.modifiers.control_key()
            && !self.modifiers.alt_key()
            && !self.modifiers.super_key()
        {
            if let Some(next) = self.step(self.modifiers.shift_key()) {
                if key.state.is_pressed() && !key.repeat && !key.synthetic {
                    self.switch(Some(next), replies);
                }
                return Ok(key.state.is_pressed());
            }
            return Ok(false);
        }
        let Some(i) = self.active() else {
            return Ok(false);
        };
        let (response, consumed) = self.entries[i]
            .field
            .checked_edit(key.state.is_pressed(), |field| {
                field.input.route_stroke(key)
            })?;
        self.record(i, response, replies);
        Ok(consumed)
    }

    pub(super) fn route(
        &mut self,
        event: &WindowEvent,
        replies: &mut Replies,
    ) -> Result<bool, AccessError> {
        if let Some(key) = KeyStroke::from_window_event(event) {
            return self.key(key, replies);
        }
        match event {
            WindowEvent::Focused(focused) => {
                if self.window_focused != *focused {
                    self.invalidate_window();
                }
                if !focused {
                    self.switch(None, replies);
                    self.pointer = None;
                    self.modifiers = Default::default();
                }
                self.window_focused = *focused;
                for entry in &mut self.entries {
                    entry.field.input.handle_window_event(event);
                }
                return Ok(false);
            }
            _ if !self.window_focused => return Ok(matches!(event, WindowEvent::Ime(_))),
            WindowEvent::ModifiersChanged(mods) => {
                self.modifiers = mods.state();
                for entry in &mut self.entries {
                    entry.field.input.modifiers = self.modifiers;
                }
                return Ok(false);
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer = (position.x.is_finite() && position.y.is_finite())
                    .then(|| Point::new(position.x.floor() as i32, position.y.floor() as i32));
            }
            WindowEvent::CursorLeft { .. } => self.pointer = None,
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state: ElementState::Pressed,
                ..
            } => {
                let Some(point) = self.pointer else {
                    return Ok(false);
                };
                let hit = self.entries.iter().rposition(|entry| {
                    entry.visible(self.clip)
                        && entry.field.input.bounds.contains(point)
                        && self.clip.is_none_or(|clip| clip.contains(point))
                });
                if let Some(i) = hit {
                    if !self.entries[i].enabled(self.clip) {
                        return Ok(true);
                    }
                    if self.active() != hit {
                        self.switch(None, replies);
                    }
                    self.entries[i].field.input.pointer = Some(point);
                    let (response, consumed) = self.entries[i].field.route_accessible(event)?;
                    self.record(i, response, replies);
                    return Ok(consumed);
                }
                self.switch(None, replies);
                return Ok(false);
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                ..
            }
            | WindowEvent::Ime(_) => {}
            _ => return Ok(false),
        }
        let Some(i) = self.active() else {
            return Ok(matches!(event, WindowEvent::Ime(_)));
        };
        let (response, consumed) = self.entries[i].field.route_accessible(event)?;
        self.record(i, response, replies);
        Ok(consumed)
    }

    pub(super) fn apply(
        &mut self,
        request: Request<'_>,
        replies: &mut Replies,
    ) -> Result<(), AccessError> {
        let i = self
            .entries
            .iter()
            .position(|entry| {
                entry
                    .snapshot
                    .as_ref()
                    .is_some_and(|s| Arc::ptr_eq(s, request.snapshot))
            })
            .ok_or(AccessError::StaleSnapshot)?;
        let previous = self.active();
        let focus = request.request.action == Action::Focus;
        if request.request.target_node != request.snapshot.field_node() {
            return Err(AccessError::WrongTarget);
        }
        if !self.entries[i].enabled(self.clip) || (!focus && previous != Some(i)) {
            return Err(AccessError::Edit(TextEditError::Unfocused));
        }
        // Validate the new target and both range endpoints before releasing
        // the old owner. A malformed request must not cancel an IME session.
        let response = request.apply(&mut self.entries[i].field)?;
        if focus
            && previous != Some(i)
            && matches!(response, TextInputResponse::Updated)
            && let Some(old) = previous
        {
            self.leave(old);
            replies.push((self.entries[old].instance, TextInputResponse::Blurred));
        }
        self.record(i, response, replies);
        Ok(())
    }
}
