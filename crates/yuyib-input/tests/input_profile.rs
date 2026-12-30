//! Public file and action APIs exercised together, without an event loop.

use std::{
    collections::BTreeSet,
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
};

use winit::{
    event::{
        DeviceId,
        ElementState::{Pressed, Released},
        MouseButton, WindowEvent,
    },
    keyboard::KeyCode,
};
use yuyib_gameplay::{
    ActionId,
    ActionPhase::{Canceled, Started},
    ActionStates,
};
use yuyib_input::{
    GamepadButton, GamepadStick, InputControl, InputProfile, MAX_PROFILE_BYTES, ProfileError,
    StickAxis, WinitProfileAdapter,
};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("yuyib-input-{}-{id}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir.join("профиль.input"))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
        let _ = fs::remove_dir(self.0.parent().unwrap());
    }
}

fn catalog() -> BTreeSet<ActionId> {
    ["view.accept", "view.previous", "view.next", "view.pan"]
        .map(ActionId::from)
        .into()
}

fn initial() -> InputProfile {
    let mut profile = InputProfile::default();
    profile
        .bind(InputControl::Key(KeyCode::Space), "view.accept")
        .unwrap();
    profile
        .bind(InputControl::Mouse(MouseButton::Back), "view.previous")
        .unwrap();
    profile
        .bind(InputControl::Button(GamepadButton::East), "view.next")
        .unwrap();
    profile
        .bind(InputControl::Axis(StickAxis::RightX), "view.pan")
        .unwrap();
    profile
}

#[test]
fn round_trip_replacement_releases_every_held_source_and_activates_the_new_key() {
    let file = Fixture::new();
    let allowed = catalog();
    let mut map = initial();
    map.save(&file.0).unwrap();
    let mut input = WinitProfileAdapter::new(InputProfile::load(&file.0, &allowed).unwrap());
    let mut states = ActionStates::default();
    assert!(input.handle_key_code(KeyCode::Space, Pressed));
    assert!(input.handle_window_event(&WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        button: MouseButton::Back,
        state: Pressed,
    }));
    assert!(input.handle_gamepad_button(GamepadButton::East, Pressed));
    assert!(input.handle_stick(GamepadStick::Right, [1.0, 0.0]));
    let events = input.emit_frame(&mut states, 1);
    assert_eq!(
        events
            .iter()
            .map(|e| e.action.clone())
            .collect::<BTreeSet<_>>(),
        allowed
    );
    assert!(events.iter().all(|e| e.phase == Started));

    map.rebind(
        InputControl::Key(KeyCode::Space),
        InputControl::Key(KeyCode::Enter),
    )
    .unwrap();
    map.save(&file.0).unwrap();
    input.load_profile(&file.0, &allowed).unwrap();
    assert_eq!(input.profile(), &map);
    assert_eq!(input.stick_axis(GamepadStick::Right), [0.0; 2]);
    assert!(!input.handle_key_code(KeyCode::Space, Released));
    assert!(!input.handle_gamepad_button(GamepadButton::East, Released));
    let events = input.emit_frame(&mut states, 2);
    assert_eq!(events.len(), 4);
    assert!(events.iter().all(|e| e.phase == Canceled));
    assert!(
        allowed
            .iter()
            .all(|id| !states.get(id).unwrap().is_active())
    );
    assert!(!input.handle_key_code(KeyCode::Space, Pressed));
    assert!(input.handle_key_code(KeyCode::Enter, Pressed));
    let events = input.emit_frame(&mut states, 3);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].action.as_str(), "view.accept");
    assert_eq!(events[0].phase, Started);
}

#[test]
fn failed_reload_preserves_held_and_pending_samples() {
    let file = Fixture::new();
    let allowed = catalog();
    let mut input = WinitProfileAdapter::new(initial());
    let mut states = ActionStates::default();
    input.handle_key_code(KeyCode::Space, Pressed);
    assert_eq!(input.emit_frame(&mut states, 1)[0].phase, Started);
    input.handle_gamepad_button(GamepadButton::East, Pressed);
    assert!(matches!(
        input.load_profile(&file.0, &allowed),
        Err(ProfileError::Io(_))
    ));
    fs::write(&file.0, vec![0; MAX_PROFILE_BYTES + 1]).unwrap();
    assert!(matches!(
        input.load_profile(&file.0, &allowed),
        Err(ProfileError::TooLarge)
    ));
    fs::write(&file.0, b"yuyib.input 1\ndeadzone 0.1\n").unwrap();
    assert!(matches!(
        input.load_profile(&file.0, &allowed),
        Err(ProfileError::Malformed(3))
    ));
    let mut unknown = InputProfile::default();
    unknown
        .bind(InputControl::Mouse(MouseButton::Left), "view.unknown")
        .unwrap();
    unknown.save(&file.0).unwrap();
    assert!(matches!(
        input.load_profile(&file.0, &allowed),
        Err(ProfileError::UnknownAction(_))
    ));
    assert_eq!(input.profile(), &initial());
    assert!(input.value(&"view.accept".into()).is_active());
    let events = input.emit_frame(&mut states, 2);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].action.as_str(), "view.next");
    assert_eq!(events[0].phase, Started);
    input.handle_key_code(KeyCode::Space, Released);
    input.disconnect_gamepad();
    assert_eq!(input.emit_frame(&mut states, 3).len(), 2);
}

#[test]
fn directories_are_not_profiles_and_missing_parents_are_not_created() {
    let file = Fixture::new();
    let dir = file.0.parent().unwrap();
    assert!(matches!(
        initial().save(dir),
        Err(ProfileError::NotRegularFile)
    ));
    assert!(matches!(
        InputProfile::load(dir, &catalog()),
        Err(ProfileError::NotRegularFile)
    ));
    assert!(matches!(
        initial().save(file.0.join("missing.input")),
        Err(ProfileError::Io(_))
    ));
    assert!(!file.0.exists());
}

#[cfg(windows)]
#[test]
fn failed_windows_rename_keeps_old_bytes_and_removes_only_the_new_temporary() {
    use std::os::windows::fs::OpenOptionsExt;

    let file = Fixture::new();
    initial().save(&file.0).unwrap();
    let old = fs::read(&file.0).unwrap();
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&file.0)
        .unwrap();
    assert!(matches!(
        InputProfile::default().save(&file.0),
        Err(ProfileError::Io(_))
    ));
    drop(lock);
    assert_eq!(fs::read(&file.0).unwrap(), old);
    assert_eq!(fs::read_dir(file.0.parent().unwrap()).unwrap().count(), 1);
    InputProfile::default().save(&file.0).unwrap();
    assert_eq!(
        InputProfile::load(&file.0, &catalog()).unwrap(),
        InputProfile::default()
    );
}
