#[path = "shortcut_profiles.rs"]
mod profiles;

use super::*;
use std::time::Duration;
use winit::{
    event::Ime,
    keyboard::{NativeKeyCode, PhysicalKey},
};
use yuyib_input::{
    KeyChord, MAX_SHORTCUTS, ShortcutError, ShortcutMap,
    ShortcutScope::{Window, Within},
};

const TIMEOUT: Duration = Duration::from_millis(500);
const CTRL: ModifiersState = ModifiersState::CONTROL;
const ROOT: WidgetId = WidgetId::new(3);

fn ctrl(code: KeyCode) -> KeyChord {
    KeyChord::new(code, CTRL)
}

fn bare(code: KeyCode) -> KeyChord {
    KeyChord::new(code, ModifiersState::empty())
}

fn map() -> ShortcutMap<Edit> {
    let mut keys = ShortcutMap::new(TIMEOUT).unwrap();
    keys.bind(Window, ctrl(KeyS), Edit::Save).unwrap();
    keys.bind_sequence(Window, [ctrl(KeyK), ctrl(KeyF)], Edit::Find)
        .unwrap();
    keys.bind_sequence(Window, [ctrl(KeyK), bare(KeyD)], Edit::Save)
        .unwrap();
    keys
}

impl Host {
    fn mapped(
        &mut self,
        keys: &ShortcutMap<Edit>,
        key: KeyStroke<'_>,
        ms: u64,
    ) -> KeyboardRoute<()> {
        self.input
            .route_shortcut_key(
                key,
                &mut self.view,
                &mut (),
                keys,
                Duration::from_millis(ms),
            )
            .unwrap()
    }

    fn notify(
        &mut self,
        keys: &ShortcutMap<Edit>,
        event: WindowEvent,
        ms: u64,
    ) -> KeyboardRoute<()> {
        self.input
            .route_shortcut_event(
                &event,
                &mut self.view,
                &mut (),
                keys,
                Duration::from_millis(ms),
            )
            .unwrap()
    }

    fn start(&mut self, keys: &ShortcutMap<Edit>, ms: u64) {
        assert_eq!(
            self.notify(keys, WindowEvent::ModifiersChanged(CTRL.into()), ms),
            State(())
        );
        assert_eq!(self.mapped(keys, press(KeyK), ms), Consumed);
        assert_eq!(
            self.input.shortcut_deadline(),
            Some(Duration::from_millis(ms) + TIMEOUT)
        );
    }
}

#[test]
fn nearest_visible_scope_owns_the_stroke_and_the_entire_sequence() {
    let mut h = Host::new();
    let mut keys = map();
    keys.bind(Within(ROOT), ctrl(KeyS), Edit::Find).unwrap();
    keys.bind(Within(SAVE), ctrl(KeyS), Edit::Save).unwrap();
    keys.bind_sequence(Within(ROOT), [ctrl(KeyK), ctrl(KeyG)], Edit::Save)
        .unwrap();
    h.notify(&keys, WindowEvent::ModifiersChanged(CTRL.into()), 0);
    assert_eq!(h.mapped(&keys, press(KeyS), 1), Ui);
    assert!(h.view.focus(MENU));
    assert_eq!(h.mapped(&keys, press(KeyS), 2), Ui);
    assert!(h.view.focus(SAVE));
    assert_eq!(h.mapped(&keys, press(KeyS), 3), Ui);
    assert_eq!((h.view.model().saves, h.view.model().searches), (2, 1));
    h.start(&keys, 4);
    // The local prefix shadows the window prefix, even on a suffix miss.
    assert_eq!(h.mapped(&keys, press(KeyF), 5), Consumed);
    assert_eq!(h.view.model().searches, 1);
    h.start(&keys, 6);
    assert_eq!(h.mapped(&keys, press(KeyG), 7), Ui);
    assert_eq!(h.view.model().saves, 3);
    assert!(h.frame(1).is_empty());
}

#[test]
fn exact_deadline_idle_tick_rewind_and_explicit_cancel_never_replay() {
    let mut h = Host::new();
    let keys = map();
    h.start(&keys, 100);
    assert!(!h.input.expire_shortcut(Duration::from_millis(599)));
    assert_eq!(h.mapped(&keys, press(KeyF), 599), Ui);
    h.start(&keys, 600);
    assert_eq!(h.mapped(&keys, press(KeyF), 1100), Consumed);
    assert!(h.input.shortcut_deadline().is_none());
    h.start(&keys, 1200);
    assert!(h.input.expire_shortcut(Duration::from_millis(1700)));
    assert!(!h.input.expire_shortcut(Duration::from_millis(1800)));
    h.start(&keys, 2000);
    assert!(!h.input.expire_shortcut(Duration::from_millis(2300)));
    assert_eq!(h.mapped(&keys, press(KeyF), 2200), Consumed);
    h.start(&keys, 2400);
    assert!(h.input.cancel_shortcut());
    assert!(!h.input.cancel_shortcut());
    assert_eq!(h.mapped(&keys, press(KeyF), 2401), Consumed);
    assert_eq!(
        h.input
            .route_shortcut_key(press(KeyK), &mut h.view, &mut (), &keys, Duration::MAX)
            .unwrap(),
        Consumed
    );
    assert_eq!(h.input.shortcut_deadline(), None);
    assert_eq!(h.view.model().searches, 1);
    assert!(h.frame(1).is_empty());
}

#[test]
fn releases_modifiers_repeats_and_layout_changes_do_not_replay_a_command() {
    let mut h = Host::new();
    let keys = map();
    h.start(&keys, 0);
    for key in [
        release(KeyK),
        repeat(KeyK),
        repeat(KeyF),
        KeyStroke {
            synthetic: true,
            ..press(KeyF)
        },
        press(ControlLeft),
    ] {
        assert_eq!(h.mapped(&keys, key, 100), Consumed);
        assert_eq!(h.input.shortcut_deadline(), Some(TIMEOUT));
    }
    assert_eq!(
        h.mapped(
            &keys,
            KeyStroke {
                text: Some("а"),
                ..press(KeyF)
            },
            499
        ),
        Ui
    );
    assert_eq!(h.mapped(&keys, repeat(KeyF), 500), Consumed);
    h.start(&keys, 600);
    h.notify(
        &keys,
        WindowEvent::ModifiersChanged(ModifiersState::empty().into()),
        601,
    );
    assert_eq!(h.mapped(&keys, release(ControlLeft), 602), Consumed);
    assert_eq!(
        h.mapped(
            &keys,
            KeyStroke {
                text: Some("в"),
                ..press(KeyD)
            },
            603
        ),
        Ui
    );
    h.notify(
        &keys,
        WindowEvent::ModifiersChanged((CTRL | ModifiersState::SHIFT).into()),
        604,
    );
    assert_eq!(h.mapped(&keys, press(KeyS), 605), Consumed);
    h.notify(&keys, WindowEvent::ModifiersChanged(CTRL.into()), 606);
    for text in ["s", "ы"] {
        assert_eq!(
            h.mapped(
                &keys,
                KeyStroke {
                    text: Some(text),
                    ..press(KeyS)
                },
                607
            ),
            Ui
        );
        assert_eq!(h.mapped(&keys, release(KeyS), 608), Consumed);
    }
    assert_eq!((h.view.model().searches, h.view.model().saves), (1, 3));
    assert!(h.frame(1).is_empty());
}

#[test]
fn mismatch_gets_one_fresh_lookup_escape_aborts_before_its_normal_action() {
    let mut h = Host::new();
    let mut keys = map();
    keys.bind(Window, bare(Escape), Edit::Find).unwrap();
    h.start(&keys, 0);
    assert_eq!(h.mapped(&keys, press(KeyS), 1), Ui);
    assert_eq!(h.view.model().saves, 1);
    h.start(&keys, 10);
    assert_eq!(h.mapped(&keys, press(KeyK), 30), Consumed);
    assert_eq!(
        h.input.shortcut_deadline(),
        Some(Duration::from_millis(530))
    );
    h.notify(
        &keys,
        WindowEvent::ModifiersChanged(ModifiersState::empty().into()),
        31,
    );
    assert_eq!(h.mapped(&keys, press(KeyW), 32), Profile);
    assert_eq!(h.frame(1), [Started]);
    assert_eq!(h.mapped(&keys, release(KeyW), 33), Profile);
    assert_eq!(h.frame(2), [Canceled]);
    assert!(h.view.focus(SAVE));
    h.start(&keys, 50);
    h.notify(
        &keys,
        WindowEvent::ModifiersChanged(ModifiersState::empty().into()),
        51,
    );
    assert_eq!(h.mapped(&keys, press(Escape), 52), Consumed);
    assert_eq!(h.view.model().searches, 0);
    assert_eq!(h.mapped(&keys, press(Escape), 53), Ui);
    assert_eq!(h.view.model().searches, 1);
    assert!(h.frame(3).is_empty());
}

#[test]
fn focus_menu_and_window_changes_retire_prefixes_and_release_old_holds() {
    let mut h = Host::new();
    let keys = map();
    assert_eq!(h.mapped(&keys, press(KeyW), 0), Profile);
    assert_eq!(h.frame(1), [Started]);
    h.start(&keys, 1);
    assert!(h.view.focus(SAVE));
    h.input.sync_keyboard_focus(&h.view, &mut ());
    assert_eq!(h.input.shortcut_deadline(), None);
    assert_eq!(h.frame(2), [Canceled]);
    assert_eq!(h.mapped(&keys, release(KeyW), 2), Consumed);
    h.start(&keys, 3);
    assert!(h.view.focus(MENU));
    assert_eq!(h.mapped(&keys, press(KeyF), 4), Consumed);
    h.start(&keys, 5);
    h.notify(
        &keys,
        WindowEvent::ModifiersChanged(ModifiersState::empty().into()),
        6,
    );
    assert_eq!(h.mapped(&keys, press(ArrowDown), 7), Ui);
    assert_eq!(h.view.open_menu(), Some(MENU));
    assert_eq!(h.input.shortcut_deadline(), None);
    h.notify(&keys, WindowEvent::ModifiersChanged(CTRL.into()), 8);
    for code in [KeyK, KeyF, KeyS] {
        assert_eq!(h.mapped(&keys, press(code), 9), Consumed);
    }
    h.notify(
        &keys,
        WindowEvent::ModifiersChanged(ModifiersState::empty().into()),
        10,
    );
    assert_eq!(h.mapped(&keys, press(Escape), 11), Ui);
    assert_eq!(h.view.open_menu(), None);
    h.start(&keys, 12);
    assert_eq!(h.notify(&keys, WindowEvent::Focused(false), 13), State(()));
    assert_eq!(h.input.shortcut_deadline(), None);
    assert_eq!(h.mapped(&keys, press(KeyS), 14), Consumed);
    h.notify(&keys, WindowEvent::Focused(true), 15);
    h.notify(&keys, WindowEvent::ModifiersChanged(CTRL.into()), 16);
    assert_eq!(h.mapped(&keys, press(KeyF), 17), Consumed);
    assert_eq!((h.view.model().searches, h.view.model().saves), (0, 0));
    assert!(h.frame(3).is_empty());
}

#[test]
fn rebinding_checks_both_strokes_and_never_steals_a_live_profile_key() {
    let mut h = Host::new();
    let mut keys = map();
    keys.bind(Within(SAVE), bare(KeyW), Edit::Find).unwrap();
    keys.check_profile(h.input.profile()).unwrap();
    h.start(&keys, 0);
    let mut profile = h.input.profile().clone();
    profile
        .rebind(InputControl::Key(KeyW), InputControl::Key(KeyD))
        .unwrap();
    assert_eq!(
        keys.check_profile(&profile),
        Err(ShortcutError::ProfileConflict(KeyD))
    );
    assert_eq!(h.input.shortcut_deadline(), Some(TIMEOUT));
    assert!(
        h.input
            .profile()
            .bindings()
            .contains_key(&InputControl::Key(KeyW))
    );
    // A caller can install an unchecked profile through the legacy API.
    h.input.replace_profile(profile);
    assert!(h.input.shortcut_deadline().is_none());
    h.start(&keys, 1);
    h.notify(
        &keys,
        WindowEvent::ModifiersChanged(ModifiersState::empty().into()),
        2,
    );
    assert_eq!(h.mapped(&keys, press(KeyD), 3), Profile);
    assert_eq!(h.frame(1), [Started]);
    assert!(h.input.shortcut_deadline().is_none());
    h.notify(&keys, WindowEvent::ModifiersChanged(CTRL.into()), 4);
    assert_eq!(h.mapped(&keys, release(KeyD), 5), Profile);
    assert_eq!(h.frame(2), [Canceled]);
    assert_eq!(h.view.model().saves, 0);
    let mut shifted = ShortcutMap::new(TIMEOUT).unwrap();
    shifted
        .bind(
            Window,
            KeyChord::new(KeyD, ModifiersState::SHIFT),
            Edit::Find,
        )
        .unwrap();
    assert_eq!(
        shifted.check_profile(h.input.profile()),
        Err(ShortcutError::ProfileConflict(KeyD))
    );
    h.notify(
        &keys,
        WindowEvent::ModifiersChanged(ModifiersState::SHIFT.into()),
        6,
    );
    assert_eq!(h.mapped(&shifted, press(KeyD), 7), Profile);
    assert_eq!(h.frame(3), [Started]);
    assert!(h.view.focus(SAVE));
    h.notify(
        &keys,
        WindowEvent::ModifiersChanged(ModifiersState::empty().into()),
        8,
    );
    assert_eq!(h.mapped(&keys, press(KeyW), 9), Ui);
    assert_eq!(h.frame(4), [Canceled]);
    assert_eq!(h.view.model().searches, 1);
}

#[test]
fn replacing_a_map_or_rebuilding_a_view_cannot_complete_an_old_prefix() {
    let mut h = Host::new();
    let mut keys = map();
    h.start(&keys, 0);
    let next = map();
    assert_eq!(h.mapped(&next, press(KeyF), 1), Consumed);
    h.start(&keys, 2);
    keys.bind(Window, ctrl(KeyR), Edit::Find).unwrap();
    assert_eq!(h.mapped(&keys, press(KeyF), 3), Consumed);
    h.start(&keys, 4);
    h.view.resize(Size::new(480, 260)).unwrap();
    assert_eq!(h.mapped(&keys, press(KeyF), 5), Consumed);
    h.start(&keys, 6);
    assert_eq!(
        keys.bind(Window, ctrl(KeyK), Edit::Save),
        Err(ShortcutError::AmbiguousPrefix(ctrl(KeyK)))
    );
    assert_eq!(
        keys.bind_sequence(Window, [ctrl(KeyK), ctrl(KeyF)], Edit::Save),
        Err(ShortcutError::Duplicate)
    );
    assert_eq!(h.mapped(&keys, press(KeyF), 7), Ui);
    assert_eq!(h.view.model().searches, 1);
    assert_eq!(h.view.model().saves, 0);
}

#[test]
fn preedit_releases_only_keyboard_holds_even_when_ime_keeps_the_key_up() {
    let mut h = Host::new();
    let keys = map();
    let preedit = || WindowEvent::Ime(Ime::Preedit("名".into(), None));
    assert_eq!(h.mapped(&keys, press(KeyW), 0), Profile);
    assert_eq!(h.frame(1), [Started]);
    assert_eq!(h.notify(&keys, preedit(), 1), Consumed);
    assert_eq!(h.frame(2), [Canceled]);
    assert_eq!(h.mapped(&keys, press(KeyW), 2), Consumed);
    h.notify(&keys, WindowEvent::Ime(Ime::Disabled), 3);
    assert_eq!(h.mapped(&keys, repeat(KeyW), 4), Consumed);
    assert!(h.frame(3).is_empty());

    assert_eq!(h.mapped(&keys, press(KeyW), 5), Profile);
    assert!(h.input.handle_gamepad_button(GamepadButton::West, Pressed));
    assert_eq!(h.frame(4), [Started]);
    h.notify(&keys, preedit(), 6);
    assert!(h.frame(5).is_empty());
    assert!(h.input.handle_gamepad_button(GamepadButton::West, Released));
    assert_eq!(h.frame(6), [Canceled]);
    assert_eq!(h.mapped(&keys, release(KeyW), 7), Consumed);
    h.notify(
        &keys,
        WindowEvent::Ime(Ime::Preedit(String::new(), None)),
        8,
    );
    assert_eq!(h.mapped(&keys, press(KeyW), 9), Profile);
    assert_eq!(h.frame(7), [Started]);
}

#[test]
fn ime_altgr_and_unidentified_strokes_are_not_commands() {
    let mut h = Host::new();
    let mut keys = map();
    keys.bind(Window, bare(KeyQ), Edit::Find).unwrap();
    h.start(&keys, 0);
    assert_eq!(
        h.notify(
            &keys,
            WindowEvent::Ime(Ime::Preedit("東京".into(), None)),
            1
        ),
        Consumed
    );
    assert!(h.input.shortcut_deadline().is_none());
    assert_eq!(h.mapped(&keys, press(KeyS), 2), Consumed);
    h.notify(&keys, WindowEvent::Ime(Ime::Commit("東京".into())), 3);
    h.start(&keys, 4);
    h.notify(
        &keys,
        WindowEvent::ModifiersChanged((CTRL | ModifiersState::ALT).into()),
        5,
    );
    assert_eq!(h.input.shortcut_deadline(), None);
    assert_eq!(
        h.mapped(
            &keys,
            KeyStroke {
                text: Some("€"),
                ..press(KeyF)
            },
            6
        ),
        Consumed
    );
    assert_eq!(h.input.shortcut_deadline(), None);
    h.notify(
        &keys,
        WindowEvent::ModifiersChanged(ModifiersState::empty().into()),
        7,
    );
    assert_eq!(h.mapped(&keys, press(AltRight), 8), Consumed);
    assert_eq!(
        h.mapped(
            &keys,
            KeyStroke {
                text: Some("@"),
                ..press(KeyQ)
            },
            9
        ),
        Consumed
    );
    h.mapped(&keys, release(AltRight), 10);
    h.start(&keys, 11);
    let unknown = KeyStroke {
        key: PhysicalKey::Unidentified(NativeKeyCode::Unidentified),
        text: Some("я"),
        ..press(KeyF)
    };
    assert_eq!(h.mapped(&keys, unknown, 12), Consumed);
    assert_eq!(h.mapped(&keys, press(KeyF), 13), Consumed);
    assert_eq!((h.view.model().searches, h.view.model().saves), (0, 0));
    assert_eq!(h.mapped(&keys, press(KeyS), 14), Ui);
    assert_eq!(h.view.model().saves, 1);
    assert!(h.frame(1).is_empty());
}

#[test]
fn rejected_dispatch_is_atomic_and_cannot_replay_or_fall_through() {
    let mut h = Host::new();
    let mut keys = map();
    keys.bind_sequence(Window, [ctrl(KeyK), ctrl(KeyS)], Edit::Invalid)
        .unwrap();
    let revision = h.view.revision();
    h.start(&keys, 0);
    assert_eq!(
        h.input
            .route_shortcut_key(press(KeyS), &mut h.view, &mut (), &keys, TIMEOUT / 2),
        Err(UiError::DuplicateWidgetId(SAVE)),
    );
    assert!(!h.view.model().invalid);
    assert_eq!(h.view.revision(), revision);
    assert_eq!(h.input.shortcut_deadline(), None);
    assert_eq!(h.mapped(&keys, repeat(KeyS), 251), Consumed);
    assert_eq!(h.view.model().saves, 0);
    assert!(h.frame(1).is_empty());
    assert_eq!(h.mapped(&keys, press(KeyS), 252), Ui);
}

#[test]
fn repeated_letter_needs_two_presses_and_unrelated_releases_still_reach_the_profile() {
    let mut h = Host::new();
    let mut keys = map();
    keys.bind_sequence(Window, [bare(KeyG), bare(KeyG)], Edit::Save)
        .unwrap();
    assert_eq!(h.mapped(&keys, press(KeyW), 0), Profile);
    assert_eq!(h.frame(1), [Started]);
    assert_eq!(h.mapped(&keys, press(KeyG), 1), Consumed);
    assert_eq!(h.mapped(&keys, repeat(KeyG), 2), Consumed);
    assert_eq!(h.mapped(&keys, release(KeyW), 3), Profile);
    assert_eq!(h.frame(2), [Canceled]);
    assert_eq!(h.mapped(&keys, release(KeyG), 4), Consumed);
    assert_eq!(h.view.model().saves, 0);
    assert_eq!(h.mapped(&keys, press(KeyG), 5), Ui);
    assert_eq!(h.view.model().saves, 1);
    assert!(h.input.shortcut_deadline().is_none());
    assert!(h.frame(3).is_empty());
}

#[test]
fn a_non_keyboard_event_expires_the_prefix_but_still_reaches_pointer_input() {
    let mut h = Host::new();
    let keys = map();
    h.start(&keys, 0);
    let pointer = WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(12., 18.),
    };
    assert_eq!(h.notify(&keys, pointer, 500), Other);
    assert_eq!(h.input.shortcut_deadline(), None);
    assert_eq!(h.mapped(&keys, press(KeyF), 501), Consumed);
    assert_eq!(h.view.model().searches, 0);
}

#[test]
fn validation_is_bounded_and_rejects_ambiguous_or_reserved_strokes() {
    for timeout in [Duration::from_millis(1), Duration::from_secs(10)] {
        assert!(ShortcutMap::<Edit>::new(timeout).is_ok());
    }
    for timeout in [
        Duration::ZERO,
        Duration::from_micros(999),
        Duration::from_secs(11),
    ] {
        assert!(matches!(
            ShortcutMap::<Edit>::new(timeout),
            Err(ShortcutError::InvalidTimeout)
        ));
    }
    let mut keys = map();
    for chord in [
        bare(Space),
        bare(Tab),
        bare(NumpadEnter),
        bare(Enter),
        ctrl(ShiftLeft),
        bare(Convert),
        KeyChord::new(KeyE, ModifiersState::from_bits_retain(u32::MAX)),
        KeyChord::new(KeyE, CTRL | ModifiersState::ALT),
    ] {
        assert_eq!(
            keys.bind(Window, chord, Edit::Find),
            Err(ShortcutError::Reserved(chord))
        );
        assert_eq!(
            keys.bind_sequence(Window, [ctrl(KeyP), chord], Edit::Save),
            Err(ShortcutError::Reserved(chord))
        );
    }
    assert_eq!(
        keys.bind_sequence(Window, [ctrl(KeyP), bare(Escape)], Edit::Save),
        Err(ShortcutError::Reserved(bare(Escape)))
    );
    keys.bind(Window, ctrl(KeyP), Edit::Save).unwrap();
    assert_eq!(
        keys.bind(Window, ctrl(KeyP), Edit::Find),
        Err(ShortcutError::Duplicate)
    );
    assert_eq!(
        keys.bind_sequence(Window, [ctrl(KeyP), ctrl(KeyP)], Edit::Find),
        Err(ShortcutError::AmbiguousPrefix(ctrl(KeyP)))
    );
    for i in 4..MAX_SHORTCUTS {
        keys.bind(Within(WidgetId::new(i as u64)), ctrl(KeyP), Edit::Find)
            .unwrap();
    }
    assert_eq!(
        keys.bind(Window, ctrl(KeyH), Edit::Find),
        Err(ShortcutError::Full)
    );
    let mut h = Host::new();
    h.start(&keys, 0);
    assert_eq!(h.mapped(&keys, press(KeyF), 1), Ui);
    assert_eq!(h.view.model().searches, 1);
}
