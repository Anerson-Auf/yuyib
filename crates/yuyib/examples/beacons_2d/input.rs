//! Only a press that starts in the world can turn into a world command.
//! The chart handles capture and focus separately through ApplicationUi.

use super::{
    hud::Announcements,
    model::{Command, Game, MAP, SlotAction, TIME},
    terrain::GRID,
};
use yuyib::{
    app::ApplicationUi,
    platform::winit::{
        event::{ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
        keyboard::{KeyCode, PhysicalKey},
    },
    ui::{Point, WidgetId, components::Navigation},
};

// On the smallest screens the picker temporarily overlays the scene.
// Hit-test its frame as well, so even the gutter never pans or orders a
// second destination underneath a chart action.
fn over_picker(ui: &ApplicationUi, [x, y]: [f64; 2]) -> bool {
    let logical = |v: f64| (v / ui.scale().factor()).round() as i32;
    ui.cached_layout()
        .and_then(|layout| layout.visible_bounds(WidgetId::new(44)))
        .is_some_and(|rect| rect.contains(Point::new(logical(x), logical(y))))
}

#[derive(Clone, Copy)]
struct WorldPress {
    point: [f64; 2],
    on_indicator: bool,
}

#[derive(Default)]
pub struct Input {
    cursor: Option<[f64; 2]>,
    down: Option<WorldPress>,
    dragging: bool,
    press: Option<Announcements>,
}

impl Input {
    pub fn held(&self) -> bool {
        self.press.is_some()
    }

    // The last rendered HUD may predate a fresh Shift+click. Bind both
    // world and chart gestures to the exact state at press time instead.
    pub fn stale_press(&self, current: Announcements) -> bool {
        self.press
            .is_some_and(|before| current.controls_changed(before))
    }

    pub fn update_hover(&self, game: &mut Game, ui: &ApplicationUi) {
        let pointer = !self.dragging
            && !game.status.paused
            && !game.pad_hints
            && !self.cursor.is_some_and(|cursor| over_picker(ui, cursor));
        game.indicator_hot = pointer && self.cursor.is_some_and(|p| game.indicator_at(p));
        game.hover = if !pointer || game.indicator_hot {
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
        game.indicator_hot = false;
    }

    // The press may still be waiting for the UI's next frame. In either
    // case Escape consumes only the gesture, leaving an active route intact.
    pub fn cancel_press(&mut self, game: &mut Game, ui: &mut ApplicationUi) -> bool {
        if !self.held() {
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
                if suspended {
                    game.shift = false;
                    if game.moving() {
                        game.command(Command::Pause);
                    }
                }
            }
            ModifiersChanged(keys) => {
                let shift = keys.state().shift_key();
                if shift == game.shift {
                    return false;
                }
                let before = game.extending();
                game.shift = shift;
                let changed = game.extending() != before;
                if changed && self.held() && !self.dragging {
                    self.cancel_press(game, ui);
                }
                return changed;
            }
            CursorMoved { position, .. } => {
                let p = [position.x, position.y];
                if let Some(press) = self.down
                    && (self.dragging || !self.stale_press(Announcements::from_game(game)))
                    && (self.dragging
                        || (p[0] - press.point[0])
                            .abs()
                            .max((p[1] - press.point[1]).abs())
                            >= 4. * ui.scale().factor())
                {
                    let start = press.point;
                    game.following = false;
                    self.dragging = true;
                    self.down = Some(WorldPress { point: p, ..press });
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
                if *state == ElementState::Pressed {
                    self.press = Some(Announcements::from_game(game));
                    self.dragging = false;
                    self.down = self
                        .cursor
                        .filter(|&[x, y]| {
                            viewport_ready
                                && !game.status.paused
                                && game.view.local_position(x, y).is_some()
                                && !over_picker(ui, [x, y])
                        })
                        .map(|point| WorldPress {
                            point,
                            on_indicator: game.indicator_at(point),
                        });
                } else {
                    // A release can be in the adapter queue with no redraw
                    // since the old order was replaced. Drop it before dispatch.
                    if self.stale_press(Announcements::from_game(game)) {
                        return self.cancel_press(game, ui);
                    }
                    self.press = None;
                    if let Some(press) = self.down.take()
                        && !self.dragging
                        && !game.status.paused
                    {
                        if press.on_indicator {
                            // A moving arrow may slide under the pointer. Never
                            // turn its press into a new destination on release.
                            game.command(Command::FramePath);
                        } else if let Some(p) = self.cursor
                            && !over_picker(ui, p)
                            && !game.indicator_at(p)
                            && let Some(cell) = game.pick(p)
                        {
                            game.travel(cell);
                        }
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
                let Some(p) = self.cursor.filter(|&p| !over_picker(ui, p)) else {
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
            KeyV => Command::FramePath,
            KeyB => Command::Bridge,
            KeyC => Command::Automatic(!game.automatic()),
            KeyE => Command::Explore,
            KeyQ => Command::Append,
            Backspace => Command::Undo,
            KeyP => Command::Pause,
            F5 => Command::Checkpoint(SlotAction::Save),
            F9 => Command::Checkpoint(SlotAction::Load),
            KeyR => Command::Replay,
            Escape if game.status.appending => Command::Append,
            Escape if game.moving() => Command::Stop,
            Escape => Command::Pause,
            _ => return,
        };
        game.command(command);
    }
}
