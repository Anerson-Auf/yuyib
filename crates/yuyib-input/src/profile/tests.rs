use super::*;
use std::collections::BTreeSet;

use winit::{
    dpi::PhysicalPosition,
    event::{
        DeviceId,
        ElementState::{Pressed, Released},
        MouseButton, MouseScrollDelta, TouchPhase, WindowEvent,
    },
    keyboard::KeyCode,
};
use yuyib_gameplay::{
    ActionPhase::{Canceled, Performed, Started},
    ActionStates, ActionValue,
};

const GOLDEN: &[u8] = b"yuyib.input 1\n\
deadzone 0.25\n\
key.KeyW navigation.up\n\
mouse.left accept\n\
pad.south accept\n\
stick.left.x motion.x\n\
wheel.up zoom.in\n\
end 5 0ff7c22a\n\
";

fn catalog() -> BTreeSet<ActionId> {
    ["accept", "navigation.up", "motion.x", "zoom.in"]
        .map(ActionId::from)
        .into()
}

fn profile() -> InputProfile {
    let mut profile = InputProfile::default();
    profile.set_stick(VirtualStick2d::new(0.25).unwrap());
    for (control, action) in [
        (InputControl::Wheel(WheelDirection::Up), "zoom.in"),
        (InputControl::Button(GamepadButton::South), "accept"),
        (InputControl::Mouse(MouseButton::Left), "accept"),
        (InputControl::Key(KeyCode::KeyW), "navigation.up"),
        (InputControl::Axis(StickAxis::LeftX), "motion.x"),
    ] {
        profile.bind(control, action).unwrap();
    }
    profile
}

fn mouse(button: MouseButton, state: winit::event::ElementState) -> WindowEvent {
    WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        state,
        button,
    }
}

#[test]
fn canonical_fixture_is_stable_and_round_trips() {
    let map = profile();
    assert_eq!(map.to_bytes(), GOLDEN);
    assert_eq!(InputProfile::from_bytes(GOLDEN, &catalog()).unwrap(), map);
    let empty = InputProfile::default();
    assert_eq!(
        InputProfile::from_bytes(&empty.to_bytes(), &BTreeSet::new()).unwrap(),
        empty
    );
    let mut all_keys = InputProfile::default();
    for &key in controls::KEYS {
        let control = InputControl::Key(key);
        assert_eq!(InputControl::from_id(&control.id().unwrap()), Some(control));
        all_keys.bind(control, "accept").unwrap();
    }
    assert_eq!(
        InputProfile::from_bytes(&all_keys.to_bytes(), &catalog()).unwrap(),
        all_keys
    );
    for id in [
        "mouse.other.0",
        "mouse.other.65535",
        "mouse.back",
        "stick.right.y",
        "pad.left_trigger2",
        "wheel.left",
    ] {
        assert_eq!(InputControl::from_id(id).unwrap().id().as_deref(), Some(id));
    }
    for id in [
        "key.Q",
        "key.keyw",
        "key.17",
        "mouse.other.01",
        "mouse.other.+5",
        "mouse.other.65536",
        "pad.unknown",
        "stick.y",
    ] {
        assert!(InputControl::from_id(id).is_none());
    }
}

#[test]
fn all_truncations_and_single_bit_changes_are_rejected() {
    let allowed = catalog();
    for size in 0..GOLDEN.len() {
        assert!(
            InputProfile::from_bytes(&GOLDEN[..size], &allowed).is_err(),
            "size {size}"
        );
    }
    for index in 0..GOLDEN.len() {
        for bit in 0..8 {
            let mut mutated = GOLDEN.to_vec();
            mutated[index] ^= 1 << bit;
            assert!(
                InputProfile::from_bytes(&mutated, &allowed).is_err(),
                "byte {index} bit {bit}"
            );
        }
    }
}

#[test]
fn invalid_files_report_specific_errors() {
    let allowed = catalog();
    let decode = |payload: &str| {
        let text = format!("yuyib.input 1\ndeadzone 0.1\n{payload}\nend 1 00000000\n");
        InputProfile::from_bytes(text.as_bytes(), &allowed).unwrap_err()
    };
    assert!(matches!(
        decode("key.KeyW accept\nkey.KeyW accept"),
        ProfileError::DuplicateControl(InputControl::Key(KeyCode::KeyW))
    ));
    assert!(matches!(
        decode("wheel.up accept\nwheel.up zoom.in"),
        ProfileError::DuplicateControl(_)
    ));
    assert!(matches!(
        decode("pad.unknown accept"),
        ProfileError::UnknownControl(3)
    ));
    assert!(
        matches!(decode("mouse.left system.exit"), ProfileError::UnknownAction(id) if id.as_str() == "system.exit")
    );
    assert!(matches!(
        decode("mouse.left accept"),
        ProfileError::Integrity
    ));
    assert!(matches!(decode("broken"), ProfileError::Malformed(3)));
    assert!(matches!(
        InputProfile::from_bytes(b"yuyib.input 42\n", &allowed),
        Err(ProfileError::UnsupportedVersion(42))
    ));
    assert!(matches!(
        InputProfile::from_bytes(b"yuyib.input 1\n\xff", &allowed),
        Err(ProfileError::InvalidUtf8(14))
    ));
    for dz in ["-0.1", "1", "NaN", "inf", "1e9999"] {
        let text = format!("yuyib.input 1\ndeadzone {dz}\nend 0 00000000\n");
        assert!(matches!(
            InputProfile::from_bytes(text.as_bytes(), &allowed),
            Err(ProfileError::InvalidDeadzone)
        ));
    }
    let too_large = vec![0; MAX_PROFILE_BYTES + 1];
    assert!(matches!(
        InputProfile::from_bytes(&too_large, &allowed),
        Err(ProfileError::TooLarge)
    ));
    assert!(matches!(
        InputProfile::from_bytes(&too_large[..MAX_PROFILE_BYTES], &allowed),
        Err(ProfileError::Malformed(1))
    ));
}

#[test]
fn binding_limits_hold_in_memory_and_on_disk() {
    let mut map = InputProfile::default();
    let key = InputControl::Key(KeyCode::Space);
    for id in [
        "",
        " embedded",
        "two words",
        "a\nb",
        "id\0",
        "я",
        "/bad",
        &"x".repeat(MAX_ACTION_ID_BYTES + 1),
    ] {
        assert!(matches!(
            map.bind(key, id),
            Err(ProfileError::InvalidAction)
        ));
    }
    let id = "x".repeat(MAX_ACTION_ID_BYTES);
    let allowed = BTreeSet::from([ActionId::from(id.as_str())]);
    for n in 0..MAX_PROFILE_BINDINGS {
        map.bind(
            InputControl::Mouse(MouseButton::Other(u16::MAX - n as u16)),
            &id,
        )
        .unwrap();
    }
    let mut bytes = map.to_bytes();
    assert!(bytes.len() <= MAX_PROFILE_BYTES);
    assert_eq!(InputProfile::from_bytes(&bytes, &allowed).unwrap(), map);
    assert!(matches!(
        map.bind(key, &id),
        Err(ProfileError::TooManyBindings)
    ));
    let index = bytes.windows(4).position(|w| w == b"end ").unwrap();
    bytes.splice(index..index, format!("key.Space {id}\n").bytes());
    assert!(matches!(
        InputProfile::from_bytes(&bytes, &allowed),
        Err(ProfileError::TooManyBindings)
    ));
}

#[test]
fn remap_uses_the_existing_player_keyboard_map_and_preserves_conflicts() {
    use crate::{PlayerCharacterBindings3d, WinitKeyboardAdapter, player_actions};
    let defaults = PlayerCharacterBindings3d::default().keyboard_map().unwrap();
    let mut map = InputProfile::from_keyboard(&defaults).unwrap();
    let initial = map.clone();
    let jump = InputControl::Key(KeyCode::Space);
    let new = InputControl::Key(KeyCode::KeyJ);
    assert!(matches!(
        map.rebind(jump, InputControl::Key(KeyCode::KeyW)),
        Err(ProfileError::DuplicateControl(_))
    ));
    assert!(matches!(
        map.rebind(new, jump),
        Err(ProfileError::Unbound(_))
    ));
    assert_eq!(map, initial);
    map.rebind(jump, new).unwrap();
    let allowed = defaults
        .bindings()
        .iter()
        .map(|b| b.action.clone())
        .collect();
    let restored = InputProfile::from_bytes(&map.to_bytes(), &allowed).unwrap();
    let mut keyboard = WinitKeyboardAdapter::new(defaults);
    let mut states = ActionStates::default();
    keyboard.handle_key_code(KeyCode::Space, Pressed);
    assert_eq!(keyboard.emit_frame(&mut states, 1)[0].phase, Started);
    keyboard.replace_map(restored.keyboard_map());
    assert_eq!(keyboard.emit_frame(&mut states, 2)[0].phase, Canceled);
    keyboard.handle_key_code(KeyCode::Space, Pressed);
    assert!(keyboard.emit_frame(&mut states, 3).is_empty());
    keyboard.handle_key_code(KeyCode::KeyJ, Pressed);
    assert_eq!(
        keyboard.emit_frame(&mut states, 4)[0].action.as_str(),
        player_actions::JUMP
    );
}

#[test]
fn shared_actions_are_sorted_and_cancel_only_after_the_last_device() {
    let mut map = profile();
    map.bind(InputControl::Key(KeyCode::Enter), "accept")
        .unwrap();
    let mut input = WinitProfileAdapter::new(map);
    let mut states = ActionStates::default();
    assert!(input.handle_key_code(KeyCode::KeyW, Pressed));
    assert!(input.handle_key_code(KeyCode::Enter, Pressed));
    assert!(!input.handle_key_code(KeyCode::Enter, Pressed));
    let events = input.emit_frame(&mut states, 1);
    assert_eq!(
        events.iter().map(|e| e.action.as_str()).collect::<Vec<_>>(),
        ["accept", "navigation.up"]
    );
    assert!(events.iter().all(|e| e.phase == Started && e.frame == 1));
    assert!(input.handle_window_event(&mouse(MouseButton::Left, Pressed)));
    assert!(input.handle_gamepad_button(GamepadButton::South, Pressed));
    assert!(input.handle_key_code(KeyCode::Enter, Released));
    assert!(input.emit_frame(&mut states, 2).is_empty());
    assert!(input.handle_window_event(&mouse(MouseButton::Left, Released)));
    assert!(input.emit_frame(&mut states, 3).is_empty());
    input.disconnect_gamepad();
    let events = input.emit_frame(&mut states, 4);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].action.as_str(), "accept");
    assert_eq!(events[0].phase, Canceled);
    assert!(states.get(&"navigation.up".into()).unwrap().is_active());
    assert!(input.emit_frame(&mut states, 5).is_empty());
}

#[test]
fn wheel_pulses_coalesce_and_end_without_a_release_event() {
    let mut map = profile();
    map.bind(InputControl::Wheel(WheelDirection::Left), "scroll.left")
        .unwrap();
    let mut input = WinitProfileAdapter::new(map);
    let mut states = ActionStates::default();
    let wheel = |phase| WindowEvent::MouseWheel {
        device_id: DeviceId::dummy(),
        delta: MouseScrollDelta::PixelDelta(PhysicalPosition::new(-1.0, 0.5)),
        phase,
    };
    assert!(!input.handle_window_event(&wheel(TouchPhase::Cancelled)));
    assert!(!input.handle_wheel(MouseScrollDelta::LineDelta(f32::NAN, 1.0)));
    assert!(input.emit_frame(&mut states, 1).is_empty());
    assert!(input.handle_window_event(&wheel(TouchPhase::Moved)));
    assert!(!input.handle_window_event(&wheel(TouchPhase::Moved)));
    let events = input.emit_frame(&mut states, 2);
    assert_eq!(events.len(), 2);
    assert!(events.iter().all(|e| e.phase == Started));
    input.handle_wheel(MouseScrollDelta::LineDelta(0.0, 2.0));
    let events = input.emit_frame(&mut states, 3);
    assert_eq!(events[0].phase, Canceled);
    assert_eq!(events[1].phase, Performed);
    assert_eq!(events[1].action.as_str(), "zoom.in");
    assert_eq!(input.emit_frame(&mut states, 4)[0].phase, Canceled);
    assert!(input.emit_frame(&mut states, 5).is_empty());
}

#[test]
fn sticks_share_deadzone_with_virtual_input_and_choose_strongest_sample() {
    let mut map = profile();
    map.bind(InputControl::Axis(StickAxis::RightX), "motion.x")
        .unwrap();
    map.bind(InputControl::Key(KeyCode::ArrowRight), "motion.x")
        .unwrap();
    let mut input = WinitProfileAdapter::new(map);
    let mut states = ActionStates::default();
    let axis = ActionId::from("motion.x");
    assert!(!input.handle_stick(GamepadStick::Left, [0.25, 0.0]));
    assert!(input.handle_stick(GamepadStick::Left, [-0.625, 0.0]));
    assert_eq!(input.value(&axis).scalar(), -0.5);
    input.handle_stick(GamepadStick::Right, [0.625, 0.0]);
    assert_eq!(input.emit_frame(&mut states, 1)[0].value.scalar(), -0.5);
    input.handle_stick(GamepadStick::Right, [1.0, 0.0]);
    assert_eq!(input.emit_frame(&mut states, 2)[0].value.scalar(), 1.0);
    input.handle_stick(GamepadStick::Left, [-1.0, 0.0]);
    input.handle_key_code(KeyCode::ArrowRight, Pressed);
    assert!(input.emit_frame(&mut states, 3).is_empty());
    input.handle_key_code(KeyCode::ArrowRight, Released);
    assert_eq!(input.emit_frame(&mut states, 4)[0].value.scalar(), -1.0);
    input.handle_stick(GamepadStick::Left, [f32::INFINITY, 0.0]);
    assert_eq!(input.stick_axis(GamepadStick::Left), [0.0; 2]);
    assert_eq!(input.emit_frame(&mut states, 5)[0].phase, Performed);
    input.disconnect_gamepad();
    assert_eq!(input.emit_frame(&mut states, 6)[0].phase, Canceled);
}

#[test]
fn focus_loss_clears_all_sources_and_ignores_background_events() {
    let mut input = WinitProfileAdapter::new(profile());
    let mut states = ActionStates::default();
    input.handle_key_code(KeyCode::KeyW, Pressed);
    input.handle_mouse_button(MouseButton::Left, Pressed);
    input.handle_gamepad_button(GamepadButton::South, Pressed);
    input.handle_stick(GamepadStick::Left, [1.0, 1.0]);
    input.handle_wheel(MouseScrollDelta::LineDelta(0.0, 1.0));
    assert_eq!(input.emit_frame(&mut states, 1).len(), 4);
    assert!(input.handle_window_event(&WindowEvent::Focused(false)));
    assert!(!input.handle_window_event(&WindowEvent::Focused(false)));
    assert!(!input.handle_key_code(KeyCode::KeyW, Pressed));
    assert!(!input.handle_window_event(&mouse(MouseButton::Left, Pressed)));
    assert!(!input.handle_gamepad_button(GamepadButton::South, Pressed));
    assert!(!input.handle_stick(GamepadStick::Left, [1.0, 0.0]));
    assert_eq!(input.stick_axis(GamepadStick::Left), [0.0; 2]);
    input.replace_profile(profile());
    assert!(!input.handle_wheel(MouseScrollDelta::LineDelta(0.0, 1.0)));
    let released = input.emit_frame(&mut states, 2);
    assert_eq!(released.len(), 4);
    assert!(released.iter().all(|e| e.phase == Canceled));
    input.handle_window_event(&WindowEvent::Focused(true));
    assert!(input.emit_frame(&mut states, 3).is_empty());
    assert!(input.handle_key_code(KeyCode::KeyW, Pressed));
    assert_eq!(input.emit_frame(&mut states, 4)[0].phase, Started);
}

#[test]
fn repeated_profile_changes_discard_pending_presses_without_losing_cancellations() {
    let mut input = WinitProfileAdapter::new(profile());
    let mut states = ActionStates::default();
    let other = ActionId::from("other.owner");
    let _ = states.submit(other.clone(), ActionValue::digital(true), 0);
    input.handle_key_code(KeyCode::KeyW, Pressed);
    input.handle_stick(GamepadStick::Left, [1.0, 0.0]);
    input.handle_gamepad_button(GamepadButton::South, Pressed);
    assert_eq!(input.emit_frame(&mut states, 1).len(), 3);
    input.handle_key_code(KeyCode::KeyW, Released);
    for id in 0..512 {
        let mut next = InputProfile::default();
        next.bind(InputControl::Key(KeyCode::KeyW), format!("test.{id}"))
            .unwrap();
        input.replace_profile(next);
        input.handle_key_code(KeyCode::KeyW, Pressed);
    }
    input.replace_profile(InputProfile::default());
    let canceled = input.emit_frame(&mut states, 2);
    assert_eq!(canceled.len(), 3);
    assert!(canceled.iter().all(|e| e.phase == Canceled));
    assert!(states.get(&other).unwrap().is_active());
    assert!(states.get(&"test.511".into()).is_none());
    assert!(input.emit_frame(&mut states, 3).is_empty());
    assert!(!input.handle_key_code(KeyCode::KeyW, Released));
}

#[cfg(feature = "gamepad")]
#[test]
fn gilrs_button_and_axis_conversion_uses_raw_pairs_without_double_filtering() {
    use gilrs::{Axis, Button};
    let mut map = profile();
    map.bind(InputControl::Axis(StickAxis::LeftY), "motion.y")
        .unwrap();
    map.bind(InputControl::Axis(StickAxis::RightY), "look.y")
        .unwrap();
    let mut input = WinitProfileAdapter::new(map);
    assert!(!input.handle_gilrs_button(Button::Unknown, Pressed));
    assert!(!input.handle_gilrs_axis(Axis::Unknown, 1.0));
    assert!(input.handle_gilrs_button(Button::South, Pressed));
    assert!(input.value(&"accept".into()).is_active());
    assert!(input.handle_gilrs_button(Button::South, Released));
    assert!(input.handle_gilrs_axis(Axis::LeftStickX, 0.625));
    assert_eq!(input.value(&"motion.x".into()).scalar(), 0.5);
    input.handle_gilrs_axis(Axis::LeftStickY, 1.0);
    let pair = input.profile().stick().filter([0.625, -1.0]);
    assert_eq!(input.stick_axis(GamepadStick::Left), pair);
    assert_eq!(input.value(&"motion.y".into()).scalar(), pair[1]);
    input.handle_gilrs_axis(Axis::RightStickY, -0.625);
    assert_eq!(input.value(&"look.y".into()).scalar(), 0.5);
    input.disconnect_gamepad();
    input.handle_gilrs_axis(Axis::LeftStickY, 1.0);
    assert_eq!(input.stick_axis(GamepadStick::Left), [0.0, -1.0]);
}

#[test]
fn extreme_finite_stick_values_saturate_without_losing_direction() {
    let mut input = WinitProfileAdapter::new(profile());
    let mut states = ActionStates::default();
    input.handle_stick(GamepadStick::Left, [f32::MAX, -f32::MAX]);
    let axis = input.stick_axis(GamepadStick::Left);
    let expected = 0.5_f32.sqrt();
    assert!((axis[0] - expected).abs() < 1e-5);
    assert!((axis[1] + expected).abs() < 1e-5);
    assert_eq!(input.emit_frame(&mut states, 1)[0].phase, Started);
    input.handle_stick(GamepadStick::Left, [f32::NAN, 1.0]);
    assert_eq!(input.emit_frame(&mut states, 2)[0].phase, Canceled);
}

#[test]
fn deadzone_encodes_canonically_and_preserves_every_valid_extreme() {
    let allowed = catalog();
    let mut map = profile();
    for deadzone in [0.0, f32::from_bits(1), 0.15, 1.0_f32.next_down()] {
        map.set_stick(VirtualStick2d::new(deadzone).unwrap());
        assert_eq!(
            InputProfile::from_bytes(&map.to_bytes(), &allowed).unwrap(),
            map
        );
    }
    map.set_stick(VirtualStick2d::new(0.0).unwrap());
    let zero = map.to_bytes();
    map.set_stick(VirtualStick2d::new(-0.0).unwrap());
    assert_eq!(map.to_bytes(), zero);
}
