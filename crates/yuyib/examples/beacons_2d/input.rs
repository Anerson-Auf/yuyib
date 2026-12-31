//! Only a press that starts in the world can turn into a world command.
//! The chart handles capture and focus separately through ApplicationUi.

use super::{
    model::{Command, Game, MAP, SlotAction, TIME},
    terrain::GRID,
};
use yuyib::{
    app::ApplicationUi,
    platform::winit::{
        event::{ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
        keyboard::{KeyCode, PhysicalKey},
    },
    ui::{WidgetId, components::Navigation},
};

#[derive(Default)]
pub struct Input {
    cursor: Option<[f64; 2]>,
    down: Option<[f64; 2]>,
    dragging: bool,
    held: bool,
}

impl Input {
    pub fn held(&self) -> bool {
        self.held
    }

    pub fn update_hover(&self, game: &mut Game) {
        game.hover = if self.dragging || game.status.paused || game.pad_hints {
            None
        } else {
            self.cursor.and_then(|p| game.pick(p))
        };
    }

    fn clear(&mut self, game: &mut Game) {
        *self = Self::default();
        game.map.cancel_pointer();
        game.daylight.cancel_pointer();
        game.wheel.clear();
        game.hover = None;
    }

    // The press may still be waiting for the UI's next frame. In either
    // case Escape consumes only the gesture, leaving an active route intact.
    pub fn cancel_press(&mut self, game: &mut Game, ui: &mut ApplicationUi) -> bool {
        if !self.held {
            return false;
        }
        let cursor = self.cursor;
        self.clear(game);
        self.cursor = cursor;
        ui.discard_pointer_input();
        true
    }

    pub fn event(
        &mut self,
        game: &mut Game,
        ui: &mut ApplicationUi,
        event: &WindowEvent,
        viewport_ready: bool,
    ) -> bool {
        use WindowEvent::*;
        match event {
            CursorLeft { .. }
            | Focused(false)
            | Occluded(true)
            | Resized(_)
            | ScaleFactorChanged { .. } => {
                self.clear(game);
                let suspended = matches!(event, Focused(false) | Occluded(true))
                    || matches!(event, Resized(size) if size.width == 0 || size.height == 0);
                if suspended && game.moving() {
                    game.command(Command::Pause);
                }
            }
            CursorMoved { position, .. } => {
                let p = [position.x, position.y];
                if let Some(start) = self.down
                    && (self.dragging
                        || (p[0] - start[0]).abs().max((p[1] - start[1]).abs())
                            >= 4. * ui.scale().factor())
                {
                    game.following = false;
                    self.dragging = true;
                    self.down = Some(p);
                    game.camera.pan_by(
                        game.view,
                        [(p[0] - start[0]) as f32, (p[1] - start[1]) as f32],
                    );
                }
                self.cursor = Some(p);
            }
            MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                self.held = *state == ElementState::Pressed;
                if self.held {
                    self.dragging = false;
                    self.down = self.cursor.filter(|&[x, y]| {
                        viewport_ready
                            && !game.status.paused
                            && game.view.local_position(x, y).is_some()
                    });
                } else {
                    if self.down.take().is_some()
                        && !self.dragging
                        && let Some(cell) = self.cursor.and_then(|p| game.pick(p))
                    {
                        game.travel(cell);
                    }
                    self.dragging = false;
                }
            }
            MouseWheel {
                phase: TouchPhase::Cancelled,
                ..
            } => game.wheel.clear(),
            MouseWheel { delta, phase, .. } if viewport_ready && game.status.paused => {
                let previous = game.daylight.value();
                if *phase == TouchPhase::Started {
                    game.wheel.clear();
                }
                if let Some(state) = ui.input_state() {
                    let lines = match delta {
                        MouseScrollDelta::LineDelta(_, y) => f64::from(*y),
                        MouseScrollDelta::PixelDelta(px) => px.y / (90. * ui.scale().factor()),
                    };
                    let _ = game.wheel.apply(&mut game.daylight, state, lines);
                }
                if *phase == TouchPhase::Ended {
                    game.wheel.clear();
                }
                return game.daylight.value() != previous;
            }
            MouseWheel { delta, .. } if viewport_ready && !game.status.paused => {
                let Some(p) = self.cursor else {
                    return false;
                };
                let steps = match delta {
                    MouseScrollDelta::LineDelta(_, lines) => *lines,
                    MouseScrollDelta::PixelDelta(px) => (px.y / 90.) as f32,
                };
                if game
                    .camera
                    .zoom_at(game.view, p, 1.18_f32.powf(steps.clamp(-5., 5.)))
                {
                    game.following = false;
                    self.down = None;
                    self.dragging = false;
                }
            }
            KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    if code == KeyCode::Escape && !event.repeat && self.cancel_press(game, ui) {
                        return true;
                    }
                    let focused = ui.input_state().and_then(|state| state.focused());
                    self.key(game, focused, code, event.repeat);
                }
            }
            _ => return false,
        }
        true
    }

    pub fn key(&mut self, game: &mut Game, focused: Option<WidgetId>, code: KeyCode, repeat: bool) {
        use KeyCode::*;
        if focused == Some(MAP) || (focused == Some(TIME) && game.status.paused) {
            let navigation = match code {
                ArrowLeft => Some(Navigation::Left),
                ArrowRight => Some(Navigation::Right),
                ArrowUp => Some(Navigation::Up),
                ArrowDown => Some(Navigation::Down),
                Home => Some(Navigation::Home),
                End => Some(Navigation::End),
                PageUp => Some(Navigation::PageUp),
                PageDown => Some(Navigation::PageDown),
                _ => None,
            };
            if let Some(direction) = navigation {
                if focused == Some(TIME) {
                    game.daylight.navigate(direction);
                } else {
                    game.map.cancel_pointer();
                    game.map.navigate(direction);
                }
                return;
            }
        }
        let [x, y] = game.route.cell();
        let goal = match code {
            KeyA | ArrowLeft => Some([x.saturating_sub(1), y]),
            KeyD | ArrowRight => Some([(x + 1).min(GRID[0] - 1), y]),
            KeyW | ArrowUp => Some([x, y.saturating_sub(1)]),
            KeyS | ArrowDown => Some([x, (y + 1).min(GRID[1] - 1)]),
            _ => None,
        };
        if let Some(p) = goal {
            if game.route.destination() != Some(p) {
                game.travel(p);
            }
            return;
        }
        if repeat {
            return;
        }
        if code == KeyT {
            game.cycle_daylight();
            return;
        }
        let command = match code {
            Digit1 => Command::Visit(0),
            Digit2 => Command::Visit(1),
            Digit3 => Command::Visit(2),
            KeyF => Command::Focus,
            KeyM => Command::Overview,
            KeyB => Command::Bridge,
            KeyC => Command::Automatic(!game.automatic()),
            KeyE => Command::Explore,
            KeyP => Command::Pause,
            F5 => Command::Checkpoint(SlotAction::Save),
            F9 => Command::Checkpoint(SlotAction::Load),
            KeyR => Command::Replay,
            Escape if game.moving() => Command::Stop,
            Escape => Command::Pause,
            _ => return,
        };
        game.command(command);
    }
}
