//! Round-trip a profile and replay input without a window or hardware.
//! Enable `gamepad` and pass `--poll` to drain the selected HID device once.
//! Pass `--bench` for timings on a full profile, independent of the frame rate.

use std::{collections::BTreeSet, error::Error, fs, hint::black_box, path::Path, time::Instant};

use winit::{
    event::{
        DeviceId,
        ElementState::{Pressed, Released},
        MouseButton, WindowEvent,
    },
    keyboard::KeyCode,
};
use yuyib_gameplay::{ActionId, ActionPhase, ActionStates};
use yuyib_input::{
    GamepadButton, GamepadStick, InputControl, InputProfile, KeyboardActionMap,
    MAX_PROFILE_BINDINGS, StickAxis, VirtualStick2d, WinitProfileAdapter,
};

fn main() -> Result<(), Box<dyn Error>> {
    let dir = std::env::temp_dir().join(format!("yuyib-input-example-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let path = dir.join("controls.input");
    let result = replay(&path);
    let cleanup = fs::remove_file(&path).and_then(|()| fs::remove_dir(&dir));
    result?;
    cleanup?;
    for arg in std::env::args_os().skip(1) {
        if arg == "--bench" {
            benchmark()?;
        } else if arg == "--poll" {
            #[cfg(feature = "gamepad")]
            poll()?;
            #[cfg(not(feature = "gamepad"))]
            return Err("Для опроса устройства включите --features gamepad".into());
        } else {
            return Err("Используйте --bench или --poll".into());
        }
    }
    Ok(())
}

#[cfg(feature = "gamepad")]
fn poll() -> Result<(), Box<dyn Error>> {
    let mut pad = yuyib_input::GilrsGamepadAdapter2d::with_default_stick()?;
    let mut profile = InputProfile::default();
    profile.bind(InputControl::Button(GamepadButton::South), "edit.accept")?;
    profile.bind(InputControl::Axis(StickAxis::LeftX), "view.pan")?;
    let mut input = WinitProfileAdapter::new(profile);
    pad.pump_into(&mut input);
    let events = input.emit_frame(&mut ActionStates::default(), 1);
    println!(
        "Опрос gilrs завершён. Активное устройство {}, событий действий {}",
        pad.has_gamepad(),
        events.len()
    );
    Ok(())
}

fn replay(path: &Path) -> Result<(), Box<dyn Error>> {
    let allowed = ["edit.accept", "edit.undo", "view.pan"]
        .map(ActionId::from)
        .into();
    let mut keys = KeyboardActionMap::new();
    keys.bind(KeyCode::Space, "edit.accept")?;
    let mut profile = InputProfile::from_keyboard(&keys)?;
    profile.bind(InputControl::Mouse(MouseButton::Back), "edit.undo")?;
    profile.bind(InputControl::Button(GamepadButton::South), "edit.accept")?;
    profile.bind(InputControl::Axis(StickAxis::LeftX), "view.pan")?;
    profile.set_stick(VirtualStick2d::new(0.25)?);
    profile.save(path)?;

    let mut input = WinitProfileAdapter::new(InputProfile::load(path, &allowed)?);
    let mut states = ActionStates::default();
    input.handle_key_code(KeyCode::Space, Pressed);
    input.handle_window_event(&WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        button: MouseButton::Back,
        state: Pressed,
    });
    input.handle_gamepad_button(GamepadButton::South, Pressed);
    input.handle_stick(GamepadStick::Left, [0.625, 0.0]);
    let started = input.emit_frame(&mut states, 1);
    assert_eq!(started.len(), 3);
    assert!(started.iter().all(|e| e.phase == ActionPhase::Started));
    assert_eq!(
        states.get(&"view.pan".into()).unwrap().value().scalar(),
        0.5
    );

    input.handle_key_code(KeyCode::Space, Released);
    assert!(input.emit_frame(&mut states, 2).is_empty());
    assert!(input.value(&"edit.accept".into()).is_active());

    let saved = fs::read(path)?;
    fs::write(path, &saved[..saved.len() / 2])?;
    assert!(input.load_profile(path, &allowed).is_err());
    assert_eq!(input.profile(), &profile);
    assert_eq!(input.stick_axis(GamepadStick::Left), [0.5, 0.0]);

    profile.rebind(
        InputControl::Key(KeyCode::Space),
        InputControl::Key(KeyCode::Enter),
    )?;
    profile.save(path)?;
    input.load_profile(path, &allowed)?;
    let released = input.emit_frame(&mut states, 3);
    assert_eq!(released.len(), 3);
    assert!(released.iter().all(|e| e.phase == ActionPhase::Canceled));
    assert!(!input.handle_key_code(KeyCode::Space, Pressed));
    assert!(input.handle_key_code(KeyCode::Enter, Pressed));
    let events = input.emit_frame(&mut states, 4);
    assert_eq!(events[0].action.as_str(), "edit.accept");
    assert_eq!(events[0].phase, ActionPhase::Started);
    println!(
        "Профиль восстановлен, повреждённая копия отклонена. Три действия сброшены, Enter работает."
    );
    Ok(())
}

fn benchmark() -> Result<(), Box<dyn Error>> {
    let mut map = InputProfile::default();
    let mut allowed = BTreeSet::new();
    for index in 0..MAX_PROFILE_BINDINGS {
        let id = ActionId::new(format!("input.{index:058}"));
        let control = match index {
            0 => InputControl::Key(KeyCode::Space),
            1 => InputControl::Mouse(MouseButton::Left),
            2 => InputControl::Button(GamepadButton::South),
            3 => InputControl::Axis(StickAxis::RightX),
            _ => InputControl::Mouse(MouseButton::Other(index as u16)),
        };
        map.bind(control, &id)?;
        allowed.insert(id);
    }
    let bytes = map.to_bytes();
    const RUNS: u64 = 1000;
    let start = Instant::now();
    for _ in 0..RUNS {
        black_box(InputProfile::from_bytes(black_box(&bytes), &allowed)?);
    }
    let decode = start.elapsed().as_secs_f64() * 1e6 / RUNS as f64;
    let mut input = WinitProfileAdapter::new(map);
    let mut states = ActionStates::default();
    println!(
        "{RUNS} повторов, {} байт, {MAX_PROFILE_BINDINGS} привязок",
        bytes.len()
    );
    println!("Среднее время разбора {decode:.2} мкс.");
    for (batch, count) in [0, 4, MAX_PROFILE_BINDINGS].into_iter().enumerate() {
        let start = Instant::now();
        for offset in 0..RUNS {
            if count > 0 {
                let state = if offset % 2 == 0 { Pressed } else { Released };
                input.handle_key_code(KeyCode::Space, state);
                input.handle_mouse_button(MouseButton::Left, state);
                input.handle_gamepad_button(GamepadButton::South, state);
                let axis = if state.is_pressed() { 1.0 } else { 0.0 };
                input.handle_stick(GamepadStick::Right, [axis, 0.0]);
                for index in 4..count {
                    input.handle_mouse_button(MouseButton::Other(index as u16), state);
                }
            }
            let frame = batch as u64 * RUNS + offset;
            let events = input.emit_frame(&mut states, frame);
            assert_eq!(black_box(events).len(), count);
        }
        let elapsed = start.elapsed().as_secs_f64() * 1e6 / RUNS as f64;
        println!("Изменений за кадр {count}, в среднем {elapsed:.3} мкс.");
    }
    Ok(())
}
