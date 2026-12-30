use super::{Controls, KeyCode, MapCamera2d, Mode, MouseButton, RenderViewport, WindowEvent};
use yuyib::platform::winit::{
    event::{MouseScrollDelta, TouchPhase},
    keyboard::{Key, NamedKey, PhysicalKey},
};

// A Windows keypad position can produce a navigation command or a digit.
// Keep WASD physical so panning works independently of the text layout.
pub(super) fn command(physical: PhysicalKey, logical: &Key) -> Option<KeyCode> {
    if let Key::Named(name) = logical {
        match name {
            NamedKey::Home => return Some(KeyCode::Home),
            NamedKey::Space => return Some(KeyCode::Space),
            NamedKey::Backspace => return Some(KeyCode::Backspace),
            NamedKey::PageUp => return Some(KeyCode::PageUp),
            NamedKey::PageDown => return Some(KeyCode::PageDown),
            NamedKey::Enter => return Some(KeyCode::Enter),
            NamedKey::ArrowUp => return Some(KeyCode::ArrowUp),
            NamedKey::ArrowDown => return Some(KeyCode::ArrowDown),
            NamedKey::ArrowLeft => return Some(KeyCode::ArrowLeft),
            NamedKey::ArrowRight => return Some(KeyCode::ArrowRight),
            NamedKey::Escape => return Some(KeyCode::Escape),
            NamedKey::Tab => return Some(KeyCode::Tab),
            _ => {}
        }
    }
    match physical {
        PhysicalKey::Code(code) => Some(code),
        PhysicalKey::Unidentified(_) => None,
    }
}

fn wheel_factor(delta: MouseScrollDelta) -> Option<f32> {
    let steps = match delta {
        MouseScrollDelta::LineDelta(_, y) => f64::from(y),
        MouseScrollDelta::PixelDelta(position) => position.y / 80.0,
    };
    (steps.is_finite() && steps != 0.0).then(|| 1.2_f32.powf(steps.clamp(-8.0, 8.0) as f32))
}

impl Controls {
    pub(super) fn plan_at(
        &self,
        parent: RenderViewport,
        cursor: [f64; 2],
    ) -> Option<RenderViewport> {
        let (handle, _) = self.layout.hit_test(parent, cursor)?;
        if handle.name() != self.plan.name() {
            return None;
        }
        handle.viewport(parent)
    }

    fn move_plan(&self, update: impl FnOnce(&mut MapCamera2d) -> bool) -> bool {
        let mut nav = self.navigation.get();
        let changed = update(&mut nav);
        if changed {
            self.navigation.set(nav);
        }
        changed
    }

    pub(super) fn plan_key(&self, parent: RenderViewport, key: KeyCode) -> bool {
        let Some(view) = self.plan.viewport(parent) else {
            return false;
        };
        let single = self.mode == Mode::Plan;
        let delta = match key {
            KeyCode::KeyW => [0.0, 48.0],
            KeyCode::KeyS => [0.0, -48.0],
            KeyCode::KeyA => [48.0, 0.0],
            KeyCode::KeyD => [-48.0, 0.0],
            KeyCode::ArrowUp if single => [0.0, 48.0],
            KeyCode::ArrowDown if single => [0.0, -48.0],
            KeyCode::ArrowLeft if single => [48.0, 0.0],
            KeyCode::ArrowRight if single => [-48.0, 0.0],
            KeyCode::Equal | KeyCode::NumpadAdd | KeyCode::Minus | KeyCode::NumpadSubtract => {
                let center = [
                    f64::from(view.x()) + 0.5 * f64::from(view.width()),
                    f64::from(view.y()) + 0.5 * f64::from(view.height()),
                ];
                let factor = if matches!(key, KeyCode::Equal | KeyCode::NumpadAdd) {
                    1.25
                } else {
                    0.8
                };
                return self.move_plan(|map| map.zoom_at(view, center, factor));
            }
            _ => return false,
        };
        self.move_plan(|map| map.pan_by(view, delta))
    }

    fn scroll(&self, parent: RenderViewport, point: [f64; 2], factor: f32) -> bool {
        if let Some(view) = self.plan_at(parent, point) {
            return self.move_plan(|map| map.zoom_at(view, point, factor));
        }
        if self
            .volume
            .viewport(parent)
            .and_then(|view| view.local_position(point[0], point[1]))
            .is_none()
        {
            return false;
        }
        let mut orbit = self.orbit.get();
        let zoom = (orbit.zoom * factor).clamp(0.6, 8.0);
        if orbit.zoom == zoom {
            return false;
        }
        orbit.zoom = zoom;
        self.orbit.set(orbit);
        true
    }

    pub(super) fn pointer_event(
        &mut self,
        parent: Option<RenderViewport>,
        event: &WindowEvent,
    ) -> bool {
        match event {
            WindowEvent::CursorLeft { .. }
            | WindowEvent::Focused(false)
            | WindowEvent::Resized(_)
            | WindowEvent::ScaleFactorChanged { .. } => {
                self.panning = false;
                self.pointer = None;
            }
            WindowEvent::CursorMoved { position, .. } => {
                let point = [position.x, position.y];
                let previous = self.pointer.replace(point);
                if self.panning {
                    let view = parent.and_then(|vp| self.plan_at(vp, point));
                    let Some((view, previous)) = view.zip(previous) else {
                        self.panning = false;
                        return false;
                    };
                    let delta = std::array::from_fn(|i| (point[i] - previous[i]) as f32);
                    return self.move_plan(|map| map.pan_by(view, delta));
                }
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Right,
                ..
            } => {
                self.panning = state.is_pressed()
                    && parent
                        .zip(self.pointer)
                        .is_some_and(|(vp, p)| self.plan_at(vp, p).is_some());
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } if state.is_pressed() && !self.panning => {
                return parent.zip(self.pointer).is_some_and(|(vp, p)| {
                    self.focus(vp, p)
                        .or_else(|| self.pick_volume(vp, p))
                        .is_some()
                });
            }
            WindowEvent::MouseWheel { delta, phase, .. } if *phase != TouchPhase::Cancelled => {
                if let Some(((vp, point), factor)) =
                    parent.zip(self.pointer).zip(wheel_factor(*delta))
                {
                    return self.scroll(vp, point, factor);
                }
            }
            _ => {}
        }
        false
    }
}
