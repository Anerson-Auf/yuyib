use super::{
    Editor,
    control::CANVAS,
    modal,
    model::{
        Action::{self, *},
        Board, Field,
    },
    panels,
};
use std::time::Duration;
use yuyib::{
    platform::winit::{
        event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
        keyboard::{KeyCode, ModifiersState, PhysicalKey},
    },
    ui::{Point, Size},
};

fn number(code: KeyCode) -> Option<usize> {
    use KeyCode::*;
    [
        Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9,
    ]
    .iter()
    .position(|key| *key == code)
}

fn shortcut(b: &Board, key: KeyCode, mods: ModifiersState, canvas: bool) -> Option<Action> {
    use KeyCode as K;
    if key == K::Escape {
        return Some(Cancel);
    }
    if b.confirm.is_some() || b.field.is_some() {
        return None;
    }
    if b.reading || b.sheet.is_some() {
        return match key {
            K::PageDown => Some(Page(1)),
            K::PageUp => Some(Page(-1)),
            _ => None,
        };
    }
    let ctrl = mods.control_key() || mods.super_key();
    if let Some(p) = &b.play {
        if let Some(slot) = number(key) {
            return p.visible().get(slot).copied().map(Choose);
        }
        return match key {
            K::Backspace => Some(Back),
            K::F5 => Some(Restart),
            K::Enter if canvas && p.node().is_none() => Some(Restart),
            K::Enter if canvas && p.visible().is_empty() => Some(Finish),
            K::Home => Some(Fit),
            K::KeyF => Some(Reveal),
            K::PageUp => Some(Page(-1)),
            K::PageDown => Some(Page(1)),
            _ => None,
        };
    }
    if ctrl {
        return match key {
            K::KeyZ if mods.shift_key() => Some(Redo),
            K::KeyZ => Some(Undo),
            K::KeyY => Some(Redo),
            K::KeyF => Some(Write(Field::Search)),
            K::KeyS => Some(Save),
            K::KeyN => Some(Write(Field::NewNode(None))),
            _ => None,
        };
    }
    if mods.alt_key() {
        return None;
    }
    match key {
        K::F5 => Some(Preview),
        K::KeyF => Some(Reveal),
        K::Home | K::Digit0 => Some(Fit),
        K::Equal | K::NumpadAdd => Some(Zoom(1)),
        K::Minus | K::NumpadSubtract => Some(Zoom(-1)),
        K::PageUp => Some(Page(-1)),
        K::PageDown => Some(Page(1)),
        K::ArrowRight | K::ArrowDown if canvas => Some(Next(1)),
        K::ArrowLeft | K::ArrowUp if canvas => Some(Next(-1)),
        K::Enter if canvas => Some(b.graph.target.map_or(Write(Field::Text), Select)),
        K::F2 => Some(Write(b.choice.map_or(Field::Text, Field::Caption))),
        _ => None,
    }
}

impl Editor {
    fn flush(&mut self) -> bool {
        if self.pending.is_some() || self.state.borrow().b.exit {
            return false;
        }
        // A queued click can open a field, or confirm exit, before the next
        // native redraw. Resolve it before deciding who owns the next key.
        self.pending = self.update(self.surface, Duration::ZERO).err();
        self.pending.is_none() && !self.state.borrow().b.exit
    }

    fn key(&mut self, key: KeyCode, repeated: bool) -> bool {
        let canvas = self
            .ui
            .input_state()
            .and_then(|s| s.focused())
            .is_none_or(|id| id == CANVAS);
        let mut state = self.state.borrow_mut();
        if let Some(cmd) = shortcut(&state.b, key, self.mods, canvas) {
            if !repeated || matches!(cmd, Next(_) | Zoom(_) | Page(_)) {
                state.dispatch(cmd);
            }
            return true;
        }
        false
    }

    fn wheel(&mut self, delta: &MouseScrollDelta) -> bool {
        let Some([x, y]) = self.cursor else {
            return false;
        };
        if !self.flush() {
            return true;
        }
        let scale = self.ui.scale();
        let Ok(logical) = scale.logical_size(self.surface) else {
            return false;
        };
        let areas = panels::split(logical);
        let factor = scale.factor();
        let (x, y) = (x / factor, y / factor);
        let p = Point::new(x.floor() as i32, y.floor() as i32);
        let amount = match delta {
            MouseScrollDelta::LineDelta(_, lines) => f64::from(*lines),
            MouseScrollDelta::PixelDelta(point) => point.y / (55. * factor),
        };
        if !amount.is_finite() || amount == 0. || areas.tiny {
            return false;
        }
        let mut state = self.state.borrow_mut();
        let b = &mut state.b;
        if b.confirm.is_some() || b.field.is_some() {
            return false;
        }
        if areas.detail.contains(p) {
            b.perform(Page(if amount < 0. { 1 } else { -1 }));
            return true;
        }
        if !areas.graph.contains(p) || b.sheet.is_some() || b.reading {
            return false;
        }
        let at = [
            x - f64::from(areas.graph.origin.x),
            y - f64::from(areas.graph.origin.y),
        ];
        b.graph.zoom_at(at, 1.19_f64.powf(amount.clamp(-6., 6.)));
        b.touch();
        true
    }

    fn dismiss_outside(&mut self) -> bool {
        let Some([x, y]) = self.cursor else {
            return false;
        };
        let scale = self.ui.scale();
        let Ok(size) = scale.logical_size(self.surface) else {
            return false;
        };
        let mut state = self.state.borrow_mut();
        let confirm = state.b.confirm.is_some();
        let search = !confirm && state.b.field == Some(Field::Search);
        if !confirm && !search {
            return false;
        }
        let scale = scale.factor();
        let p = Point::new((x / scale).floor() as i32, (y / scale).floor() as i32);
        if modal::area(size, search, confirm).contains(p) {
            return false;
        }
        state.dispatch(Cancel);
        true
    }

    pub(super) fn event(&mut self, event: &WindowEvent) -> bool {
        if self.state.borrow().b.exit {
            return true;
        }
        self.tips.event(event);
        match event {
            WindowEvent::Focused(focus) => {
                self.focused = *focus;
                if !focus {
                    self.mods = ModifiersState::empty();
                    self.cursor = None;
                    let mut state = self.state.borrow_mut();
                    state.b.graph.abort();
                    state.b.touch();
                }
            }
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = Some([position.x, position.y])
            }
            WindowEvent::CursorLeft { .. } => self.cursor = None,
            WindowEvent::Resized(sz) => {
                self.surface = Size::new(sz.width, sz.height);
                self.state.borrow_mut().b.graph.abort();
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                self.state.borrow_mut().b.graph.abort();
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } if self.focused && self.dismiss_outside() => return true,
            WindowEvent::MouseWheel { delta, .. } if self.focused && self.wheel(delta) => {
                return true;
            }
            _ => {}
        }
        let text_or_press = matches!(event, WindowEvent::Ime(_))
            || matches!(event, WindowEvent::KeyboardInput {event: key, ..} if key.state.is_pressed());
        if self.focused && text_or_press && !self.flush() {
            return true;
        }
        if let WindowEvent::KeyboardInput {
            event: key,
            is_synthetic: false,
            ..
        } = event
            && self.focused
            && key.state == ElementState::Pressed
            && let PhysicalKey::Code(code) = key.physical_key
        {
            if code == KeyCode::Escape {
                let mut state = self.state.borrow_mut();
                if state.visible
                    && state.b.confirm.is_none()
                    && state
                        .active
                        .as_ref()
                        .is_some_and(|a| a.input.editor().marked_range().is_some())
                {
                    return state.text_event(event);
                }
                drop(state);
                return self.key(code, key.repeat);
            }
            let editing = {
                let state = self.state.borrow();
                state.visible
                    && state.b.confirm.is_none()
                    && state
                        .active
                        .as_ref()
                        .is_some_and(|a| a.input.editor().is_focused())
            };
            if !editing && self.key(code, key.repeat) {
                return true;
            }
        }
        let text = self.state.borrow_mut().text_event(event);
        if matches!(
            event,
            WindowEvent::KeyboardInput { .. } | WindowEvent::Ime(_)
        ) && text
        {
            return true;
        }
        self.ui.handle_window_event(event) || text
    }
}
