use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use winit::{
    event::{ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
    keyboard::{KeyCode, ModifiersState},
};
use yuyib_gameplay::{ActionEvent, ActionId, ActionStates, ActionValue};

use super::{
    GamepadButton, GamepadStick, InputControl, InputProfile, ProfileError, WheelDirection,
};
use crate::{WinitInputUpdate, WinitKeyboardAdapter};

mod routing;
mod shortcuts;
pub use routing::{KeyStroke, KeyboardRoute, KeyboardTextInput, TextKeyFilter};
pub use shortcuts::{
    KeyChord, MAX_SHORTCUTS, ShortcutError, ShortcutKeys, ShortcutMap, ShortcutRegistry,
    ShortcutScope,
};

/// A frame-buffered input profile for one window and one local player.
///
/// This adapter owns the actions in its profile. Route devices through the
/// same adapter when their bindings overlap, then call [`Self::emit_frame`]
/// once per frame. Events are ordered by action ID.
pub struct WinitProfileAdapter {
    profile: InputProfile,
    keyboard: WinitKeyboardAdapter,
    focused: bool,
    modifiers: ModifiersState,
    text_keys: TextKeyFilter,
    shortcuts: shortcuts::ShortcutState,
    raw: [[f32; 2]; 2],
    // Only active non-keyboard inputs are sampled. Keys retain the existing
    // many-to-one and repeat handling of WinitKeyboardAdapter.
    samples: BTreeMap<ActionId, BTreeMap<InputControl, ActionValue>>,
    dirty: BTreeSet<ActionId>,
    emitted: BTreeMap<ActionId, ActionValue>,
}

impl WinitProfileAdapter {
    /// Starts focused with no held controls.
    #[must_use]
    pub fn new(profile: InputProfile) -> Self {
        Self {
            keyboard: WinitKeyboardAdapter::new(profile.keyboard_map()),
            profile,
            focused: true,
            modifiers: ModifiersState::empty(),
            text_keys: TextKeyFilter::default(),
            shortcuts: shortcuts::ShortcutState::default(),
            raw: [[0.0; 2]; 2],
            samples: BTreeMap::new(),
            dirty: BTreeSet::new(),
            emitted: BTreeMap::new(),
        }
    }

    /// The active assignments. Edit a clone before replacing the profile.
    #[must_use]
    pub const fn profile(&self) -> &InputProfile {
        &self.profile
    }

    /// Installs a complete map and clears physical state. The next frame
    /// releases previously emitted actions unless newly pressed again.
    /// Pending unevaluated presses do not leak across the change.
    pub fn replace_profile(&mut self, profile: InputProfile) {
        let map = profile.keyboard_map();
        self.keyboard.replace_map(map);
        self.profile = profile;
        self.reset_samples();
    }

    /// Reads and validates the whole profile before touching the adapter.
    /// Call outside the render loop, or load on a worker and use
    /// [`Self::replace_profile`] at the frame boundary instead.
    ///
    /// # Errors
    /// On [`InputProfile::load`] failure, leaves the current map, held controls,
    /// focus and pending events intact.
    pub fn load_profile(
        &mut self,
        path: impl AsRef<Path>,
        allowed: &BTreeSet<ActionId>,
    ) -> Result<(), ProfileError> {
        let profile = InputProfile::load(path, allowed)?;
        self.replace_profile(profile);
        Ok(())
    }

    fn reset_samples(&mut self) {
        self.cancel_shortcut();
        self.text_keys.reset();
        self.raw = [[0.0; 2]; 2];
        self.samples.clear();
        // Repeated replacements before a frame retain only actual outstanding
        // cancellations, never the union of every intermediate profile.
        self.keyboard.take_changes();
        self.dirty = self.emitted.keys().cloned().collect();
    }

    /// Routes a Winit event. Returns whether focus or a bound source changed.
    /// Synthetic presses and auto-repeat cannot resurrect a held key after
    /// focus loss or a profile swap. Releases are accepted while focused.
    pub fn handle_window_event(&mut self, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::Focused(focused) => {
                let changed = self.focused != *focused;
                self.focused = *focused;
                if !focused {
                    self.modifiers = ModifiersState::empty();
                    self.shortcuts = shortcuts::ShortcutState::default();
                    self.release_keyboard();
                    self.reset_samples();
                }
                changed
            }
            _ if !self.focused => false,
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
                false
            }
            WindowEvent::KeyboardInput {
                event: key,
                is_synthetic,
                ..
            } => {
                if key.state.is_pressed() && (*is_synthetic || key.repeat) {
                    return false;
                }
                self.keyboard.handle_window_event(event) == WinitInputUpdate::KeyChanged
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.handle_mouse_button(*button, *state)
            }
            WindowEvent::MouseWheel { delta, phase, .. } if *phase != TouchPhase::Cancelled => {
                self.handle_wheel(*delta)
            }
            _ => false,
        }
    }

    /// Routes an identified physical transition from a host that filters repeats.
    pub fn handle_key_code(&mut self, key: KeyCode, state: ElementState) -> bool {
        self.focused && self.keyboard.handle_key_code(key, state) == WinitInputUpdate::KeyChanged
    }

    /// Routes one mouse button transition without requiring a cursor position.
    pub fn handle_mouse_button(&mut self, button: MouseButton, state: ElementState) -> bool {
        self.sample(
            InputControl::Mouse(button),
            ActionValue::digital(state.is_pressed()),
        )
    }

    /// Coalesces wheel deltas into at most one pulse per direction per frame.
    /// Positive X maps to right, positive Y to up. Non-finite deltas are ignored.
    pub fn handle_wheel(&mut self, delta: MouseScrollDelta) -> bool {
        use WheelDirection::{Down, Left, Right, Up};
        let (x, y) = match delta {
            MouseScrollDelta::LineDelta(x, y) => (f64::from(x), f64::from(y)),
            MouseScrollDelta::PixelDelta(point) => (point.x, point.y),
        };
        if !x.is_finite() || !y.is_finite() {
            return false;
        }
        let mut changed = false;
        for (value, negative, positive) in [(x, Left, Right), (y, Down, Up)] {
            if value != 0.0 {
                let direction = if value > 0.0 { positive } else { negative };
                changed |= self.sample(InputControl::Wheel(direction), ActionValue::digital(true));
            }
        }
        changed
    }

    /// Routes a gamepad button using the same semantic state as keys and mouse.
    pub fn handle_gamepad_button(&mut self, button: GamepadButton, state: ElementState) -> bool {
        self.sample(
            InputControl::Button(button),
            ActionValue::digital(state.is_pressed()),
        )
    }

    /// Routes a decoded gilrs button transition from the selected device.
    #[cfg(feature = "gamepad")]
    pub fn handle_gilrs_button(&mut self, button: gilrs::Button, state: ElementState) -> bool {
        use gilrs::Button;
        let button = match button {
            Button::South => GamepadButton::South,
            Button::East => GamepadButton::East,
            Button::North => GamepadButton::North,
            Button::West => GamepadButton::West,
            Button::C => GamepadButton::C,
            Button::Z => GamepadButton::Z,
            Button::LeftTrigger => GamepadButton::LeftTrigger,
            Button::LeftTrigger2 => GamepadButton::LeftTrigger2,
            Button::RightTrigger => GamepadButton::RightTrigger,
            Button::RightTrigger2 => GamepadButton::RightTrigger2,
            Button::Start => GamepadButton::Start,
            Button::Select => GamepadButton::Select,
            Button::Mode => GamepadButton::Mode,
            Button::LeftThumb => GamepadButton::LeftThumb,
            Button::RightThumb => GamepadButton::RightThumb,
            Button::DPadLeft => GamepadButton::DPadLeft,
            Button::DPadRight => GamepadButton::DPadRight,
            Button::DPadUp => GamepadButton::DPadUp,
            Button::DPadDown => GamepadButton::DPadDown,
            Button::Unknown => return false,
        };
        self.handle_gamepad_button(button, state)
    }

    /// Updates one raw gilrs component. Converts Y-up to Y-down before
    /// filtering the pair. Other hardware axes are ignored.
    #[cfg(feature = "gamepad")]
    pub fn handle_gilrs_axis(&mut self, axis: gilrs::Axis, value: f32) -> bool {
        use gilrs::Axis;
        let (stick, component) = match axis {
            Axis::LeftStickX => (GamepadStick::Left, 0),
            Axis::LeftStickY => (GamepadStick::Left, 1),
            Axis::RightStickX => (GamepadStick::Right, 0),
            Axis::RightStickY => (GamepadStick::Right, 1),
            _ => return false,
        };
        let mut raw = self.raw[stick as usize];
        raw[component] = if component == 0 { value } else { -value };
        self.handle_stick(stick, raw)
    }

    /// Samples both components together, filtering the raw pair exactly once.
    /// Supply normalized right-positive, down-positive values. Non-finite
    /// samples release both axes. Returns whether a bound component changed.
    pub fn handle_stick(&mut self, stick: GamepadStick, raw: [f32; 2]) -> bool {
        if !self.focused {
            return false;
        }
        self.raw[stick as usize] = if raw.iter().all(|v| v.is_finite()) {
            raw
        } else {
            [0.0; 2]
        };
        let filtered = self.stick_axis(stick);
        let mut changed = false;
        for (axis, value) in stick.axes().into_iter().zip(filtered) {
            changed |= self.sample(InputControl::Axis(axis), ActionValue::new(value));
        }
        changed
    }

    /// Returns the filtered pair for hosts consuming a 2D movement vector.
    #[must_use]
    pub fn stick_axis(&self, stick: GamepadStick) -> [f32; 2] {
        self.profile.stick.filter(self.raw[stick as usize])
    }

    /// Releases the current gamepad while preserving keyboard and mouse holds.
    pub fn disconnect_gamepad(&mut self) {
        self.raw = [[0.0; 2]; 2];
        for (action, samples) in &mut self.samples {
            let count = samples.len();
            samples.retain(|control, _| {
                !matches!(control, InputControl::Button(_) | InputControl::Axis(_))
            });
            if samples.len() != count {
                self.dirty.insert(action.clone());
            }
        }
    }

    fn sample(&mut self, control: InputControl, value: ActionValue) -> bool {
        if !self.focused {
            return false;
        }
        let Some(action) = self.profile.bindings.get(&control) else {
            return false;
        };
        let samples = if let Some(samples) = self.samples.get_mut(action) {
            samples
        } else if value.is_active() {
            self.samples.entry(action.clone()).or_default()
        } else {
            return false;
        };
        let changed = if value.is_active() {
            samples.insert(control, value) != Some(value)
        } else {
            samples.remove(&control).is_some()
        };
        if changed {
            self.dirty.insert(action.clone());
        }
        changed
    }

    /// Current semantic value before frame emission. The greatest absolute
    /// value wins, with digital controls first, then left X, left Y, right X
    /// and right Y on ties.
    #[must_use]
    pub fn value(&self, action: &ActionId) -> ActionValue {
        if self.keyboard.is_active(action) {
            return ActionValue::digital(true);
        }
        let mut best = ActionValue::default();
        if let Some(samples) = self.samples.get(action) {
            for &value in samples.values() {
                if value.scalar().abs() > best.scalar().abs() {
                    best = value;
                }
            }
        }
        best
    }

    /// Submits each changed action at most once. Consecutive wheel frames
    /// perform the same action again. The first idle frame releases the pulse.
    pub fn emit_frame(&mut self, states: &mut ActionStates, frame: u64) -> Vec<ActionEvent> {
        let mut dirty = self.keyboard.take_changes();
        dirty.append(&mut self.dirty);
        let mut events = Vec::new();
        for action in dirty {
            let value = self.value(&action);
            let mut pulse = false;
            if let Some(samples) = self.samples.get_mut(&action) {
                let count = samples.len();
                samples.retain(|control, _| !matches!(control, InputControl::Wheel(_)));
                if count != samples.len() {
                    pulse = true;
                    self.dirty.insert(action.clone());
                }
            }
            if !pulse && self.emitted.get(&action).copied().unwrap_or_default() == value {
                continue;
            }
            if value.is_active() {
                self.emitted.insert(action.clone(), value);
            } else {
                self.emitted.remove(&action);
            }
            if let Some(event) = states.submit(action, value, frame) {
                events.push(event);
            }
        }
        events
    }
}
