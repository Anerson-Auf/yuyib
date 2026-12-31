//! Poll only while focused. Idle samples never acquire a swapchain texture.
//! Commands enter the same retained tree as the keyboard and accessibility.
use super::{
    Command, Demo, Game, Result,
    model::{MAP, OrderKey, TIME},
    terrain::{Cell, DRAWBRIDGE},
};
use std::time::{Duration, Instant};
use yuyib::{
    app::{ApplicationUi, UiPoll},
    input::{GamepadButton as Key, GamepadNavigation2d, GilrsGamepadAdapter2d},
    ui::{KeyboardInput, Size, WidgetId, components::Navigation},
};

#[cfg(test)]
#[path = "pad/itinerary.rs"]
mod itinerary;
#[cfg(test)]
#[path = "pad/tests.rs"]
mod tests;

const CONNECTED: Duration = Duration::from_millis(16);
const SCANNING: Duration = Duration::from_millis(125);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Intent {
    Move {
        direction: Navigation,
        paused: bool,
        clock: bool,
    },
    Press(Key),
    Route(Key, OrderKey),
    Confirm(Target),
    Disconnected,
}

// Record what the player saw when pressing A. A native event or UIA
// command can change the target before the game acquires the next frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Target {
    widget: Option<WidgetId>,
    cell: Option<Cell>,
    daylight: Option<u32>,
    route: OrderKey,
    paused: bool,
    won: bool,
    raised: bool,
}

impl Target {
    fn current(ui: &ApplicationUi, game: &Game) -> Self {
        let widget = ui.input_state().and_then(|s| s.focused());
        Self {
            widget,
            cell: (widget == Some(MAP)).then(|| game.map.cursor()),
            daylight: (widget == Some(TIME)).then(|| game.daylight.value()),
            route: game.order_key(),
            paused: game.status.paused,
            won: game.status.won(),
            raised: game.status.raised,
        }
    }
}

fn button(key: Key, ui: &ApplicationUi, game: &Game) -> Option<Intent> {
    let playing = !game.status.paused && !game.status.won();
    match key {
        Key::South => Some(Intent::Confirm(Target::current(ui, game))),
        Key::RightThumb if game.status.target.is_none() => None,
        Key::North if !playing => None,
        Key::West if !playing || game.route.cell() == DRAWBRIDGE => None,
        Key::East if game.status.won() => None,
        Key::North | Key::East | Key::RightThumb => Some(Intent::Route(key, game.order_key())),
        _ => Some(Intent::Press(key)),
    }
}

#[derive(Default)]
struct Sample {
    stick: [f32; 2],
    dpad: [i8; 2],
    pressed: Option<Intent>,
    paused: bool,
    clock: bool,
}

impl Sample {
    fn read(
        device: &mut GilrsGamepadAdapter2d,
        drain: bool,
        ui: &ApplicationUi,
        game: &Game,
    ) -> Option<Self> {
        device.pump();
        if device.take_disconnected() {
            // A replacement may already be connected in the same pump.
            device.reset_controls();
            return None;
        }
        // A release can be flushed between sampling and the next frame.
        // Do not queue a controller edge from inside a pointer gesture.
        if drain || game.daylight.dragging() {
            device.reset_controls();
        }
        if !device.has_gamepad() {
            return None;
        }
        let mut held = |key| i8::from(device.take_button_pressed(key) || device.button_held(key));
        let dpad = [
            held(Key::DPadRight) - held(Key::DPadLeft),
            held(Key::DPadDown) - held(Key::DPadUp),
        ];
        // Always consume simultaneous edges. Never carry a second action
        // into a newly opened menu, particularly a stale confirmation.
        let mut pressed = None;
        for key in [
            Key::Start,
            Key::East,
            Key::LeftTrigger,
            Key::RightTrigger,
            Key::South,
            Key::West,
            Key::North,
            Key::Select,
            Key::LeftThumb,
            Key::RightThumb,
        ] {
            if device.take_button_pressed(key) && pressed.is_none() {
                pressed = button(key, ui, game);
            }
        }
        Some(Self {
            stick: device.left_stick_axis(),
            dpad,
            pressed,
            paused: game.status.paused,
            clock: ui.input_state().and_then(|state| state.focused()) == Some(TIME),
        })
    }
}

#[derive(Default)]
struct Sampler {
    motion: GamepadNavigation2d,
    previous: Option<Instant>,
    next: Option<Instant>,
    connected: bool,
    drain: bool,
    pending: Option<Intent>,
}

impl Sampler {
    fn reset(&mut self) {
        self.motion.reset();
        self.previous = None;
        self.next = None;
        self.drain = true;
        self.pending = None;
    }

    fn poll(&mut self, now: Instant, read: impl FnOnce(bool) -> Option<Sample>) -> UiPoll {
        if self.next.is_some_and(|at| now < at) {
            return UiPoll {
                next: self.next,
                redraw: false,
            };
        }
        let elapsed = self
            .previous
            .replace(now)
            .map_or(Duration::ZERO, |then| now.saturating_duration_since(then));
        let result = read(std::mem::take(&mut self.drain));
        let connected = result.is_some();
        let intent = if let Some(sample) = result {
            let direction = self.motion.update(sample.stick, sample.dpad, elapsed);
            sample.pressed.or_else(|| {
                direction.map(|direction| Intent::Move {
                    direction,
                    paused: sample.paused,
                    clock: sample.clock,
                })
            })
        } else {
            self.motion.reset();
            self.connected.then_some(Intent::Disconnected)
        };
        self.connected = connected;
        self.next = now.checked_add(if connected { CONNECTED } else { SCANNING });
        if let Some(action) = intent {
            // Coalesce a delayed frame. A release must never activate the
            // object that replaced a dismissed control.
            if self.pending != Some(Intent::Disconnected)
                && (self.pending.is_none()
                    || matches!(
                        action,
                        Intent::Disconnected
                            | Intent::Press(Key::East | Key::Start)
                            | Intent::Route(Key::East, _)
                    ))
            {
                self.pending = Some(action);
            }
        }
        UiPoll {
            next: self.next,
            redraw: intent.is_some(),
        }
    }
}

pub(super) struct Pad {
    device: GilrsGamepadAdapter2d,
    sampling: Sampler,
}

impl Pad {
    pub fn open() -> Result<Self> {
        Ok(Self {
            device: GilrsGamepadAdapter2d::with_default_stick()?,
            sampling: Sampler::default(),
        })
    }

    pub fn reset(&mut self) {
        self.sampling.reset();
    }

    pub fn poll(&mut self, now: Instant, ui: &ApplicationUi, game: &Game) -> UiPoll {
        self.sampling
            .poll(now, |drain| Sample::read(&mut self.device, drain, ui, game))
    }
}

impl Demo {
    pub(super) fn pad_active(&self) -> bool {
        self.focused && !self.occluded && self.surface.width != 0 && self.surface.height != 0
    }

    pub(super) fn pad_event(&mut self, event: &super::WindowEvent) {
        use super::WindowEvent::*;
        if !self.pad_active()
            && let Some(pad) = &mut self.pad
        {
            pad.reset();
        }
        if matches!(
            event,
            MouseInput { .. } | KeyboardInput { .. } | MouseWheel { .. } | CursorMoved { .. }
        ) && std::mem::take(&mut self.game.borrow_mut().pad_hints)
        {
            // Recompose before buffering the first pointer move. A late
            // refresh would retire the hover that activated the new hints.
            self.ui.component_refresh().expect("typed HUD").request();
        }
    }

    pub(super) fn gamepad_input(&mut self, size: Size) -> Result<()> {
        if let Some(action) = self
            .pad
            .as_mut()
            .and_then(|pad| pad.sampling.pending.take())
        {
            self.pad_action(action, size)?;
        }
        Ok(())
    }

    fn pad_action_current(&self, action: Intent) -> bool {
        let game = self.game.borrow();
        if !self.pad_active() || self.input.held() || game.daylight.dragging() {
            return false;
        }
        // A direction belongs to the chart or to the pause menu that was
        // visible when sampled. Confirm also belongs to one exact target.
        match action {
            Intent::Move { paused, clock, .. } => {
                let on_clock = self.ui.input_state().and_then(|s| s.focused()) == Some(TIME);
                paused == game.status.paused && clock == on_clock
            }
            Intent::Confirm(expected) => expected == Target::current(&self.ui, &game),
            Intent::Route(_, order) => game.order_key() == order,
            Intent::Press(_) | Intent::Disconnected => true,
        }
    }

    fn pad_action(&mut self, action: Intent, size: Size) -> Result<()> {
        if action == Intent::Disconnected {
            let mut game = self.game.borrow_mut();
            if game.pad_hints {
                game.pad_hints = false;
                self.tips.clear();
            }
            if game.moving() && self.pad_route == game.session() {
                game.command(Command::Pause);
            }
            self.pad_route = None;
            return Ok(());
        }
        if !self.pad_action_current(action) {
            return Ok(());
        }
        let status = self.game.borrow().status;
        let session = self.game.borrow().session();
        let playing = !status.paused && !status.won();
        {
            let mut game = self.game.borrow_mut();
            game.map.cancel_pointer();
            game.pad_hints = true;
        }
        let focused = self.ui.input_state().and_then(|s| s.focused());
        let visible = |id| {
            self.ui
                .cached_layout()
                .and_then(|l| l.visible_bounds(id))
                .is_some()
        };
        let mut show_tip = false;
        match action {
            Intent::Move {
                direction: direction @ (Navigation::Left | Navigation::Right),
                paused: true,
                clock: true,
            } if focused == Some(TIME) => {
                // A keyboard or wheel change can arrive after the previous
                // mount but before this queued direction. Start from the time
                // shown by the live dial, including at the midnight limit.
                if self.displayed.get() != super::hud::Announcements::from_game(&self.game.borrow())
                {
                    self.ui.component_refresh().expect("typed HUD").request();
                }
                // Consume both directions even at the ends. Up/Down and the
                // bumpers remain available to leave the slider.
                show_tip = self.ui.navigate_slider(size, direction)?;
            }
            Intent::Move { direction, .. } if playing && visible(MAP) => {
                if focused == Some(MAP) || self.ui.focus_control(size, MAP)? {
                    self.game.borrow_mut().map.navigate(direction);
                    show_tip = true;
                }
            }
            Intent::Press(Key::LeftTrigger | Key::RightTrigger) | Intent::Move { .. } => {
                let previous = matches!(
                    action,
                    Intent::Press(Key::LeftTrigger)
                        | Intent::Move {
                            direction: Navigation::Left | Navigation::Up,
                            ..
                        }
                );
                let key = if previous {
                    KeyboardInput::ShiftTab
                } else {
                    KeyboardInput::Tab
                };
                show_tip = self.ui.control_input(size, key)?;
            }
            Intent::Confirm(_) => {
                if focused.is_none() {
                    show_tip = (playing && self.ui.focus_control(size, MAP)?)
                        || self.ui.control_input(size, KeyboardInput::Tab)?;
                } else {
                    self.ui.control_input(size, KeyboardInput::Enter)?;
                }
            }
            Intent::Route(key, _) | Intent::Press(key) => {
                let command = match key {
                    Key::RightThumb => Some(Command::FramePath),
                    Key::Start if status.won() => Some(Command::Replay),
                    Key::Start => Some(Command::Pause),
                    Key::East if status.paused => Some(Command::Pause),
                    Key::East if status.appending => Some(Command::Append),
                    Key::East if self.game.borrow().moving() => Some(Command::Stop),
                    Key::East if !self.tips.dismiss() && playing => Some(Command::Pause),
                    Key::West if playing => Some(Command::Bridge),
                    Key::North if playing && status.target.is_some() => Some(Command::Append),
                    Key::North if playing => Some(Command::Explore),
                    Key::Select => Some(Command::Overview),
                    Key::LeftThumb => Some(Command::Focus),
                    _ => None,
                };
                if let Some(command) = command {
                    self.game.borrow_mut().command(command);
                }
            }
            Intent::Disconnected => unreachable!(),
        }
        let after = self.game.borrow();
        if after.session() != session || (status.paused && !after.status.paused) {
            self.pad_route = after.session();
        }
        self.tips.controller(show_tip);
        Ok(())
    }
}
