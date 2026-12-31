//! Feed decoded events through the same controls as the pump without opening HID.

use super::{
    Axis, Button, Controls,
    EventType::{Connected, Disconnected},
    GamepadButton, WinitProfileAdapter,
};
use crate::{GamepadStick, InputControl, InputProfile};
use winit::{
    event::ElementState::{Pressed, Released},
    keyboard::KeyCode,
};

#[test]
fn short_taps_survive_release_and_coalesce_until_taken() {
    let mut pad = Controls::default();
    assert!(!pad.take_button_pressed(GamepadButton::South));
    for _ in 0..2 {
        pad.button(Button::South, Pressed, None);
        pad.button(Button::South, Released, None);
    }
    assert!(!pad.button_held(GamepadButton::South));
    assert!(pad.take_button_pressed(GamepadButton::South));
    assert!(!pad.take_button_pressed(GamepadButton::South));
}

#[test]
fn consuming_an_edge_keeps_the_hold_and_repeated_presses_do_not_rearm_it() {
    let mut pad = Controls::default();
    pad.button(Button::East, Released, None);
    assert!(!pad.take_button_pressed(GamepadButton::East));
    pad.button(Button::East, Pressed, None);
    assert!(pad.button_held(GamepadButton::East));
    assert!(pad.take_button_pressed(GamepadButton::East));
    assert!(pad.button_held(GamepadButton::East));
    pad.button(Button::East, Pressed, None);
    assert!(!pad.take_button_pressed(GamepadButton::East));
    pad.button(Button::East, Released, None);
    assert!(!pad.button_held(GamepadButton::East));
    pad.button(Button::East, Pressed, None);
    assert!(pad.take_button_pressed(GamepadButton::East));
}

#[test]
fn all_mapped_buttons_have_independent_holds_and_edges() {
    let mut pad = Controls::default();
    let buttons = [
        Button::South,
        Button::East,
        Button::North,
        Button::West,
        Button::C,
        Button::Z,
        Button::LeftTrigger,
        Button::LeftTrigger2,
        Button::RightTrigger,
        Button::RightTrigger2,
        Button::Select,
        Button::Start,
        Button::Mode,
        Button::LeftThumb,
        Button::RightThumb,
        Button::DPadUp,
        Button::DPadDown,
        Button::DPadLeft,
        Button::DPadRight,
    ];
    for button in buttons {
        let mapped = GamepadButton::from_gilrs(button).unwrap();
        assert!(!pad.button_held(mapped));
        pad.button(button, Pressed, None);
        assert!(pad.button_held(mapped));
    }
    assert_eq!(GamepadButton::from_gilrs(Button::Unknown), None);
    pad.button(Button::Unknown, Released, None);
    for button in buttons {
        let mapped = GamepadButton::from_gilrs(button).unwrap();
        assert!(pad.button_held(mapped));
        pad.button(button, Released, None);
        assert!(!pad.button_held(mapped));
        assert!(pad.take_button_pressed(mapped));
        assert!(!pad.take_button_pressed(mapped));
    }
    pad.button(Button::Unknown, Pressed, None);
    assert_eq!((pad.held, pad.pressed), (0, 0));
}

#[test]
fn focus_reset_clears_axes_holds_and_unread_taps_then_accepts_a_fresh_press() {
    let mut pad = Controls::default();
    pad.axis(Axis::LeftStickX, 0.5, None);
    pad.axis(Axis::LeftStickY, 0.75, None);
    pad.axis(Axis::RightStickY, -1.0, None);
    pad.button(Button::DPadRight, Pressed, None);
    pad.button(Button::South, Pressed, None);
    pad.button(Button::South, Released, None);
    assert_eq!(pad.raw, [0.5, -0.75]);
    assert!(pad.button_held(GamepadButton::DPadRight));
    pad.reset(None);
    assert_eq!(pad.raw, [0.0; 2]);
    assert!(!pad.button_held(GamepadButton::DPadRight));
    assert!(!pad.take_button_pressed(GamepadButton::DPadRight));
    assert!(!pad.take_button_pressed(GamepadButton::South));
    pad.button(Button::DPadRight, Pressed, None);
    assert!(pad.take_button_pressed(GamepadButton::DPadRight));
}

#[test]
fn one_transition_feeds_both_local_edges_and_profile_samples() {
    let mut map = InputProfile::default();
    map.bind(InputControl::Button(GamepadButton::LeftTrigger2), "aim")
        .unwrap();
    let mut input = WinitProfileAdapter::new(map);
    let mut pad = Controls::default();
    pad.button(Button::LeftTrigger2, Pressed, Some(&mut input));
    assert!(pad.button_held(GamepadButton::LeftTrigger2));
    assert!(input.value(&"aim".into()).is_active());
    pad.button(Button::LeftTrigger2, Released, Some(&mut input));
    assert!(!input.value(&"aim".into()).is_active());
    assert!(pad.take_button_pressed(GamepadButton::LeftTrigger2));
    // The local edge does not require a binding.
    pad.button(Button::West, Pressed, Some(&mut input));
    assert!(pad.take_button_pressed(GamepadButton::West));
    assert!(input.handle_gilrs_button(Button::LeftTrigger2, Pressed));
    assert!(input.value(&"aim".into()).is_active());
    assert!(!input.handle_gilrs_button(Button::Unknown, Pressed));
}

#[test]
fn disconnect_survives_immediate_reconnect_and_later_input_until_taken() {
    for replacement in [1, 2] {
        let mut pad = Controls::default();
        let mut active = None;
        pad.event(&mut active, 1, Connected, None);
        pad.button(Button::South, Pressed, None);

        // All three events can be drained before the host samples the adapter.
        pad.event(&mut active, 1, Disconnected, None);
        pad.event(&mut active, replacement, Connected, None);
        pad.button(Button::East, Pressed, None);
        assert_eq!(active, Some(replacement));
        assert!(!pad.button_held(GamepadButton::South));
        assert!(!pad.take_button_pressed(GamepadButton::South));

        // Further pumps may update controls before the host reads the loss.
        pad.axis(Axis::LeftStickX, 0.75, None);
        pad.button(Button::East, Released, None);
        assert!(pad.take_disconnected());
        assert!(!pad.take_disconnected());
        assert_eq!(pad.raw, [0.75, 0.0]);
        assert!(pad.take_button_pressed(GamepadButton::East));
    }
}

#[test]
fn disconnect_of_an_unselected_device_neither_claims_nor_clears_controls() {
    let mut pad = Controls::default();
    let mut active = None;
    pad.event(&mut active, 2, Disconnected, None);
    assert_eq!(active, None);
    assert!(!pad.take_disconnected());

    pad.event(&mut active, 1, Connected, None);
    pad.button(Button::Start, Pressed, None);
    pad.event(&mut active, 2, Connected, None);
    pad.event(&mut active, 2, Disconnected, None);
    assert_eq!(active, Some(1));
    assert!(!pad.take_disconnected());
    assert!(pad.button_held(GamepadButton::Start));
    assert!(pad.take_button_pressed(GamepadButton::Start));
}

#[test]
fn disconnects_coalesce_and_explicit_reset_discards_the_notification() {
    let mut pad = Controls::default();
    let mut active = None;
    for id in [1, 2] {
        pad.event(&mut active, id, Connected, None);
        pad.event(&mut active, id, Disconnected, None);
    }
    assert!(pad.take_disconnected());
    assert!(!pad.take_disconnected());
    pad.event(&mut active, 2, Disconnected, None);
    assert!(!pad.take_disconnected());

    pad.event(&mut active, 3, Connected, None);
    pad.event(&mut active, 3, Disconnected, None);
    pad.event(&mut active, 4, Connected, None);
    pad.reset(None);
    assert!(!pad.take_disconnected());
    assert_eq!(active, Some(4));
}

#[test]
fn disconnect_releases_profile_gamepad_samples_but_keeps_keyboard_input() {
    let mut map = InputProfile::default();
    map.bind(InputControl::Button(GamepadButton::Start), "pause")
        .unwrap();
    map.bind(InputControl::Key(KeyCode::KeyW), "walk").unwrap();
    let mut input = WinitProfileAdapter::new(map);
    assert!(input.handle_key_code(KeyCode::KeyW, Pressed));
    let mut pad = Controls::default();
    let mut active = Some(1);
    pad.button(Button::Start, Pressed, Some(&mut input));
    pad.axis(Axis::LeftStickY, 1.0, Some(&mut input));
    assert!(input.value(&"pause".into()).is_active());
    assert_eq!(input.stick_axis(GamepadStick::Left), [0.0, -1.0]);
    pad.event(&mut active, 1, Disconnected, Some(&mut input));
    assert_eq!(active, None);
    assert!(pad.take_disconnected());
    assert_eq!(pad.raw, [0.0; 2]);
    assert!(!pad.button_held(GamepadButton::Start));
    assert!(!pad.take_button_pressed(GamepadButton::Start));
    assert!(!input.value(&"pause".into()).is_active());
    assert_eq!(input.stick_axis(GamepadStick::Left), [0.0; 2]);
    assert!(input.value(&"walk".into()).is_active());
}
