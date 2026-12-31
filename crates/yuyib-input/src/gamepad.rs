//! Optional gilrs HID adapter for 2D sticks and buttons.
//!
//! Enable with crate feature `gamepad`. Host pumps events each frame, then
//! injects [`GilrsGamepadAdapter2d::left_stick_axis`] into playable loops via
//! `set_external_move_axis`. Y is flipped to match Y-down sprite space.

use std::{error::Error, fmt};

use gilrs::{
    Axis, Button, EventType, Filter, GamepadId, Gilrs, GilrsBuilder,
    ev::filter::{Jitter, axis_dpad_to_button, deadzone},
};

use crate::{GamepadButton, VirtualStick2d, WinitProfileAdapter};
use winit::event::ElementState;

#[cfg(test)]
mod tests;

/// Polls one gamepad. Call either [`Self::pump`] or [`Self::pump_into`] once
/// per frame before sampling axes, held buttons and pending presses.
pub struct GilrsGamepadAdapter2d {
    gilrs: Gilrs,
    stick: VirtualStick2d,
    active: Option<GamepadId>,
    controls: Controls,
}

impl GamepadButton {
    pub(crate) fn from_gilrs(button: Button) -> Option<Self> {
        Some(match button {
            Button::South => Self::South,
            Button::East => Self::East,
            Button::North => Self::North,
            Button::West => Self::West,
            Button::C => Self::C,
            Button::Z => Self::Z,
            Button::LeftTrigger => Self::LeftTrigger,
            Button::LeftTrigger2 => Self::LeftTrigger2,
            Button::RightTrigger => Self::RightTrigger,
            Button::RightTrigger2 => Self::RightTrigger2,
            Button::Start => Self::Start,
            Button::Select => Self::Select,
            Button::Mode => Self::Mode,
            Button::LeftThumb => Self::LeftThumb,
            Button::RightThumb => Self::RightThumb,
            Button::DPadLeft => Self::DPadLeft,
            Button::DPadRight => Self::DPadRight,
            Button::DPadUp => Self::DPadUp,
            Button::DPadDown => Self::DPadDown,
            Button::Unknown => return None,
        })
    }

    // The 19 contiguous profile variants fit in a word. Hardware button
    // codes are sparse and never used as bit positions.
    const fn bit(self) -> u32 {
        1 << self as u32
    }
}

#[derive(Default)]
struct Controls {
    raw: [f32; 2],
    held: u32,
    pressed: u32,
    disconnected: bool,
}

impl Controls {
    // Keep device selection testable with plain IDs, without opening gilrs.
    fn event<Id: Copy + PartialEq>(
        &mut self,
        active: &mut Option<Id>,
        id: Id,
        event: EventType,
        input: Option<&mut WinitProfileAdapter>,
    ) {
        if active.is_none() && !matches!(event, EventType::Disconnected) {
            *active = Some(id);
        }
        if *active != Some(id) {
            return;
        }
        match event {
            EventType::AxisChanged(axis, value, _) => self.axis(axis, value, input),
            EventType::ButtonPressed(button, _) => {
                self.button(button, ElementState::Pressed, input);
            }
            EventType::ButtonReleased(button, _) => {
                self.button(button, ElementState::Released, input);
            }
            EventType::Disconnected => {
                *active = None;
                self.reset(input);
                self.disconnected = true;
            }
            _ => {}
        }
    }

    fn axis(&mut self, axis: Axis, value: f32, input: Option<&mut WinitProfileAdapter>) {
        if let Some(adapter) = input {
            adapter.handle_gilrs_axis(axis, value);
        }
        match axis {
            Axis::LeftStickX => self.raw[0] = value,
            Axis::LeftStickY => self.raw[1] = -value,
            _ => {}
        }
    }

    fn button(
        &mut self,
        button: Button,
        state: ElementState,
        input: Option<&mut WinitProfileAdapter>,
    ) {
        let Some(button) = GamepadButton::from_gilrs(button) else {
            return;
        };
        let bit = button.bit();
        if state.is_pressed() {
            self.pressed |= bit & !self.held;
            self.held |= bit;
        } else {
            self.held &= !bit;
        }
        if let Some(adapter) = input {
            adapter.handle_gamepad_button(button, state);
        }
    }

    fn button_held(&self, button: GamepadButton) -> bool {
        self.held & button.bit() != 0
    }

    fn take_button_pressed(&mut self, button: GamepadButton) -> bool {
        let bit = button.bit();
        let pending = self.pressed & bit != 0;
        self.pressed &= !bit;
        pending
    }

    fn take_disconnected(&mut self) -> bool {
        std::mem::take(&mut self.disconnected)
    }

    fn reset(&mut self, input: Option<&mut WinitProfileAdapter>) {
        *self = Self::default();
        if let Some(adapter) = input {
            adapter.disconnect_gamepad();
        }
    }
}

/// Failure constructing the gilrs adapter.
#[derive(Debug)]
pub enum GilrsGamepadError2d {
    /// gilrs backend failed to start.
    Init(String),
}

impl fmt::Display for GilrsGamepadError2d {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Init(message) => write!(formatter, "gilrs gamepad: {message}"),
        }
    }
}

impl Error for GilrsGamepadError2d {}

impl GilrsGamepadAdapter2d {
    /// Opens gilrs with the given stick filter.
    ///
    /// # Errors
    ///
    /// Returns gilrs init failures.
    pub fn new(stick: VirtualStick2d) -> Result<Self, GilrsGamepadError2d> {
        // Select the filter chain while pumping. The default gilrs chain
        // would otherwise rescale stick axes before the profile sees them.
        let gilrs = GilrsBuilder::new()
            .with_default_filters(false)
            .set_update_state(false)
            .build()
            .map_err(|error| GilrsGamepadError2d::Init(error.to_string()))?;
        Ok(Self {
            gilrs,
            stick,
            active: None,
            controls: Controls::default(),
        })
    }

    /// Opens gilrs with the default ~15% deadzone.
    ///
    /// # Errors
    ///
    /// Returns gilrs init failures.
    pub fn with_default_stick() -> Result<Self, GilrsGamepadError2d> {
        Self::new(VirtualStick2d::default())
    }

    /// Drains gilrs events and updates axes, held buttons and press edges.
    pub fn pump(&mut self) {
        self.pump_events(None);
    }

    /// Drains once into both this adapter and the active input profile.
    /// Use instead of [`Self::pump`]. The profile receives raw axes so its
    /// own configured radial deadzone is applied only once.
    pub fn pump_into(&mut self, input: &mut WinitProfileAdapter) {
        self.pump_events(Some(input));
    }

    fn next_event(&mut self, raw_sticks: bool) -> Option<gilrs::Event> {
        let event = self
            .gilrs
            .next_event()
            .filter_ev(&axis_dpad_to_button, &mut self.gilrs);
        if raw_sticks {
            return event;
        }
        // Preserve the original gilrs defaults for standalone pump().
        event
            .filter_ev(&Jitter::new(), &mut self.gilrs)
            .filter_ev(&deadzone, &mut self.gilrs)
    }

    fn pump_events(&mut self, mut input: Option<&mut WinitProfileAdapter>) {
        while let Some(event) = self.next_event(input.is_some()) {
            if event.is_dropped() {
                continue;
            }
            self.gilrs.update(&event);
            self.controls.event(
                &mut self.active,
                event.id,
                event.event,
                input.as_deref_mut(),
            );
        }
    }

    /// Filtered left-stick axis in sprite right/down space, typically `[-1, 1]`.
    #[must_use]
    pub fn left_stick_axis(&self) -> [f32; 2] {
        self.stick.filter(self.controls.raw)
    }

    /// Whether this button is currently down. Reading it leaves press edges intact.
    #[must_use]
    pub fn button_held(&self, button: GamepadButton) -> bool {
        self.controls.button_held(button)
    }

    /// Consumes one pending press, even if the button has already been released.
    /// Multiple presses before a read coalesce. A held button needs a release
    /// before it can register another press.
    pub fn take_button_pressed(&mut self, button: GamepadButton) -> bool {
        self.controls.take_button_pressed(button)
    }

    /// Consumes the same press as `take_button_pressed(GamepadButton::South)`
    /// (A / Cross). Reading either one clears it for both.
    pub fn take_jump_pressed(&mut self) -> bool {
        self.take_button_pressed(GamepadButton::South)
    }

    /// Consumes the pending loss of the selected gamepad. Multiple losses
    /// coalesce until read or explicitly cleared by [`Self::reset_controls`].
    /// Check this even when [`Self::has_gamepad`] is true. A replacement can
    /// connect in the same pump, and later pumps preserve the notification.
    /// Reading it leaves the new device's input intact.
    pub fn take_disconnected(&mut self) -> bool {
        self.controls.take_disconnected()
    }

    /// Clears local axes, holds, pending presses and the disconnect notification
    /// while keeping the device selected. On focus return, drain queued events
    /// first, read [`Self::take_disconnected`] if needed, then reset.
    /// For a separate profile use [`WinitProfileAdapter::disconnect_gamepad`]
    /// to release its gamepad samples too.
    pub fn reset_controls(&mut self) {
        self.controls.reset(None);
    }

    /// Returns whether any gamepad is currently tracked.
    #[must_use]
    pub const fn has_gamepad(&self) -> bool {
        self.active.is_some()
    }
}
