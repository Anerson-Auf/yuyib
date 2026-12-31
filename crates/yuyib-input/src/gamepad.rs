//! Optional gilrs HID adapter for 2D virtual sticks.
//!
//! Enable with crate feature `gamepad`. Host pumps events each frame, then
//! injects [`GilrsGamepadAdapter2d::left_stick_axis`] into playable loops via
//! `set_external_move_axis`. Y is flipped to match Y-down sprite space.

use std::{error::Error, fmt};

use gilrs::{
    Axis, Button, EventType, Filter, GamepadId, Gilrs, GilrsBuilder,
    ev::filter::{Jitter, axis_dpad_to_button, deadzone},
};

use crate::{VirtualStick2d, WinitProfileAdapter};
use winit::event::ElementState;

/// Polls gilrs and exposes a filtered left-stick axis for 2D movement.
pub struct GilrsGamepadAdapter2d {
    gilrs: Gilrs,
    stick: VirtualStick2d,
    active: Option<GamepadId>,
    raw: [f32; 2],
    jump_pressed: bool,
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
            raw: [0.0, 0.0],
            jump_pressed: false,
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

    /// Drains gilrs events and updates stick / jump edge state.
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
            if self.active.is_none() {
                self.active = Some(event.id);
            }
            if self.active != Some(event.id) {
                continue;
            }
            match event.event {
                EventType::AxisChanged(axis, value, _) => {
                    if let Some(adapter) = input.as_deref_mut() {
                        adapter.handle_gilrs_axis(axis, value);
                    }
                    match axis {
                        Axis::LeftStickX => self.raw[0] = value,
                        Axis::LeftStickY => self.raw[1] = -value,
                        _ => {}
                    }
                }
                EventType::ButtonPressed(button, _) => {
                    if let Some(adapter) = input.as_deref_mut() {
                        adapter.handle_gilrs_button(button, ElementState::Pressed);
                    }
                    self.jump_pressed |= button == Button::South;
                }
                EventType::ButtonReleased(button, _) => {
                    if let Some(adapter) = input.as_deref_mut() {
                        adapter.handle_gilrs_button(button, ElementState::Released);
                    }
                }
                EventType::Disconnected => {
                    if let Some(adapter) = input.as_deref_mut() {
                        adapter.disconnect_gamepad();
                    }
                    self.active = None;
                    self.raw = [0.0, 0.0];
                    self.jump_pressed = false;
                }
                _ => {}
            }
        }
    }

    /// Filtered left-stick axis in sprite right/down space, typically `[-1, 1]`.
    #[must_use]
    pub fn left_stick_axis(&self) -> [f32; 2] {
        self.stick.filter(self.raw)
    }

    /// Consumes a South-button press edge (A / Cross) for jump.
    pub fn take_jump_pressed(&mut self) -> bool {
        let pressed = self.jump_pressed;
        self.jump_pressed = false;
        pressed
    }

    /// Returns whether any gamepad is currently tracked.
    #[must_use]
    pub const fn has_gamepad(&self) -> bool {
        self.active.is_some()
    }
}
