use super::*;
use crate::common::Fixture;
use std::fs;
use yuyib_input::{
    MAX_PROFILE_BYTES, ProfileError, ShortcutProfile, ShortcutProfileError as Error,
    ShortcutRegistry,
};

fn catalog() -> ShortcutRegistry<Edit> {
    let mut keys = ShortcutRegistry::new(TIMEOUT).unwrap();
    keys.register("plan.save", Edit::Save).unwrap();
    keys.register("plan.find", Edit::Find).unwrap();
    keys.register_in("layers", "layers.find", Edit::Find)
        .unwrap();
    keys.register_in("layers", "layers.save", Edit::Save)
        .unwrap();
    keys
}

fn defaults() -> ShortcutProfile {
    let mut profile = ShortcutProfile::default();
    profile.set("plan.save", ctrl(KeyS)).unwrap();
    profile.set("plan.find", [ctrl(KeyK), ctrl(KeyF)]).unwrap();
    profile.set("layers.find", ctrl(KeyS)).unwrap();
    profile
}

#[test]
fn reload_retires_a_prefix_and_preserves_a_removed_default_and_other_device_state() {
    let file = Fixture::new();
    let mut h = Host::new();
    let mut keys = catalog();
    keys.apply(&mut h.input, defaults(), |_| None).unwrap();
    let mut edit = keys.profile().clone();
    assert!(edit.unbind("plan.save"));
    edit.set("plan.find", [ctrl(KeyK), ctrl(KeyP)]).unwrap();
    keys.apply_and_save(&mut h.input, edit.clone(), &file.0, |_| None)
        .unwrap();
    let saved = fs::read(&file.0).unwrap();
    assert_eq!(saved, edit.to_bytes());
    assert_eq!(ShortcutProfile::load(&file.0).unwrap(), edit);
    let text = std::str::from_utf8(&saved).unwrap();
    assert!(text.contains("layers.find C+key.KeyS\n"));
    assert!(!text.contains("plan.save"));

    let mut restarted = catalog();
    restarted
        .apply(&mut h.input, defaults(), |_| Some(SAVE))
        .unwrap();
    let devices = h.input.profile().to_bytes();
    assert_eq!(h.mapped(restarted.map(), press(KeyW), 0), Profile);
    assert_eq!(h.frame(1), [Started]);
    h.start(restarted.map(), 1);
    restarted
        .load(&mut h.input, &file.0, |_| Some(MENU))
        .unwrap();
    assert_eq!(h.input.shortcut_deadline(), None);
    assert_eq!(h.input.profile().to_bytes(), devices);
    assert!(h.frame(2).is_empty());
    assert_eq!(h.mapped(restarted.map(), release(KeyW), 2), Profile);
    assert_eq!(h.frame(3), [Canceled]);
    for code in [KeyF, KeyP, KeyS] {
        assert_eq!(h.mapped(restarted.map(), press(code), 3), Consumed);
    }
    h.start(restarted.map(), 4);
    assert_eq!(h.mapped(restarted.map(), repeat(KeyP), 5), Consumed);
    let russian = KeyStroke {
        text: Some("з"),
        ..press(KeyP)
    };
    assert_eq!(h.mapped(restarted.map(), russian, 6), Ui);
    assert_eq!(h.mapped(restarted.map(), repeat(KeyP), 7), Consumed);
    assert_eq!((h.view.model().saves, h.view.model().searches), (0, 1));

    // An explicitly empty snapshot must not re-enable the host's defaults.
    ShortcutProfile::default().save(&file.0).unwrap();
    h.start(restarted.map(), 8);
    restarted
        .load(&mut h.input, &file.0, |_| Some(MENU))
        .unwrap();
    assert!(restarted.profile().bindings().is_empty());
    for code in [KeyK, KeyP, KeyS] {
        assert_eq!(h.mapped(restarted.map(), press(code), 9), Consumed);
    }
    assert!(h.input.shortcut_deadline().is_none());
    assert_eq!(h.view.model().searches, 1);
}

#[test]
fn closed_panels_remain_dormant_and_remount_follows_only_the_new_widget_id() {
    let mut h = Host::new();
    let mut keys = catalog();
    let mut assignments = defaults();
    assignments
        .set("layers.save", [ctrl(KeyK), ctrl(KeyD)])
        .unwrap();
    let mut lookups = 0;
    keys.apply(&mut h.input, assignments, |scope| {
        assert_eq!(scope, "layers");
        lookups += 1;
        None
    })
    .unwrap();
    assert_eq!(lookups, 1);
    let saved = keys.profile().to_bytes();
    h.notify(keys.map(), WindowEvent::ModifiersChanged(CTRL.into()), 0);
    assert!(h.view.focus(SAVE));
    assert_eq!(h.mapped(keys.map(), press(KeyS), 1), Ui);
    assert_eq!((h.view.model().saves, h.view.model().searches), (1, 0));
    keys.remount(&mut h.input, |_| Some(SAVE)).unwrap();
    assert_eq!(h.mapped(keys.map(), press(KeyS), 2), Ui);
    h.start(keys.map(), 3);
    keys.remount(&mut h.input, |_| None).unwrap();
    assert_eq!(h.input.shortcut_deadline(), None);
    assert_eq!(h.mapped(keys.map(), press(KeyD), 4), Consumed);
    keys.remount(&mut h.input, |_| Some(MENU)).unwrap();
    assert_eq!(h.mapped(keys.map(), press(KeyS), 5), Ui);
    assert!(h.view.focus(MENU));
    assert_eq!(h.mapped(keys.map(), press(KeyS), 6), Ui);
    assert_eq!((h.view.model().saves, h.view.model().searches), (2, 2));
    assert_eq!(keys.profile().to_bytes(), saved);
    assert!(h.frame(1).is_empty());
}

#[test]
fn bad_files_and_unknown_commands_keep_the_live_map_and_the_pending_sequence() {
    let file = Fixture::new();
    let mut h = Host::new();
    let mut keys = catalog();
    keys.apply(&mut h.input, defaults(), |_| None).unwrap();
    h.start(keys.map(), 0);
    assert!(matches!(
        keys.load(&mut h.input, &file.0, |_| None),
        Err(Error::File(ProfileError::Io(_)))
    ));
    assert!(matches!(
        keys.load(&mut h.input, file.0.parent().unwrap(), |_| None),
        Err(Error::File(ProfileError::NotRegularFile))
    ));
    fs::write(&file.0, vec![0; MAX_PROFILE_BYTES + 1]).unwrap();
    assert!(matches!(
        keys.load(&mut h.input, &file.0, |_| None),
        Err(Error::File(ProfileError::TooLarge))
    ));
    let mut bytes = defaults().to_bytes();
    let ix = bytes.windows(4).position(|w| w == b"KeyF").unwrap();
    bytes[ix + 3] = b'R';
    fs::write(&file.0, &bytes).unwrap();
    assert!(matches!(
        keys.load(&mut h.input, &file.0, |_| None),
        Err(Error::File(ProfileError::Integrity))
    ));
    let mut unknown = defaults();
    unknown.set("plan.save", ctrl(KeyX)).unwrap();
    unknown.set("removed.action", ctrl(KeyF)).unwrap();
    unknown.save(&file.0).unwrap();
    assert!(
        matches!(keys.load(&mut h.input,&file.0, |_| None),Err(Error::UnknownCommand(name)) if name=="removed.action")
    );
    assert_eq!(keys.profile(), &defaults());
    assert_eq!(h.input.shortcut_deadline(), Some(TIMEOUT));
    assert_eq!(h.mapped(keys.map(), press(KeyF), 10), Ui);
    assert_eq!(h.mapped(keys.map(), press(KeyX), 11), Consumed);
    assert_eq!(h.mapped(keys.map(), press(KeyS), 12), Ui);
    assert_eq!((h.view.model().searches, h.view.model().saves), (1, 1));
}

#[test]
fn conflicts_in_a_closed_panel_or_the_device_profile_cannot_replace_the_file() {
    let file = Fixture::new();
    let mut h = Host::new();
    let mut keys = catalog();
    keys.apply_and_save(&mut h.input, defaults(), &file.0, |_| None)
        .unwrap();
    let initial = fs::read(&file.0).unwrap();
    h.start(keys.map(), 0);
    let mut edit = defaults();
    edit.set("layers.save", ctrl(KeyS)).unwrap();
    assert!(matches!(
        keys.apply_and_save(&mut h.input, edit.clone(), &file.0, |_| None),
        Err(Error::Binding { command, reason: ShortcutError::Duplicate }) if command == "layers.save"
    ));
    edit.set("layers.save", [ctrl(KeyS), ctrl(KeyX)]).unwrap();
    assert!(matches!(
        keys.apply_and_save(&mut h.input, edit.clone(), &file.0, |_| None),
        Err(Error::Binding { command, reason: ShortcutError::AmbiguousPrefix(_) }) if command == "layers.save"
    ));
    edit.set("layers.find", [ctrl(KeyS), ctrl(KeyX)]).unwrap();
    assert!(matches!(
        keys.apply_and_save(&mut h.input, edit, &file.0, |_| None),
        Err(Error::Binding { command, reason: ShortcutError::Duplicate }) if command == "layers.save"
    ));
    for keys_to_check in [
        [ctrl(KeyK), bare(KeyW)],
        [KeyChord::new(KeyW, ModifiersState::SHIFT), ctrl(KeyP)],
    ] {
        let mut edit = defaults();
        edit.set("plan.find", keys_to_check).unwrap();
        assert!(matches!(
            keys.apply_and_save(&mut h.input, edit, &file.0, |_| None),
            Err(Error::Shortcut(ShortcutError::ProfileConflict(KeyW)))
        ));
    }
    assert_eq!(keys.profile(), &defaults());
    assert_eq!(fs::read(&file.0).unwrap(), initial);
    assert_eq!(h.input.shortcut_deadline(), Some(TIMEOUT));
    assert_eq!(h.mapped(keys.map(), press(KeyF), 1), Ui);
    assert_eq!(h.view.model().searches, 1);
}

#[test]
fn a_swap_is_checked_as_one_table_and_a_collision_in_a_new_file_is_rejected() {
    let file = Fixture::new();
    let mut h = Host::new();
    let mut keys = catalog();
    keys.apply(&mut h.input, defaults(), |_| Some(SAVE))
        .unwrap();
    let mut edit = keys.profile().clone();
    edit.set("plan.save", [ctrl(KeyK), ctrl(KeyF)]).unwrap();
    edit.save(&file.0).unwrap();
    assert!(matches!(
        keys.load(&mut h.input, &file.0, |_| Some(SAVE)),
        Err(Error::Binding {command, reason: ShortcutError::Duplicate}) if command == "plan.save"
    ));
    assert_eq!(keys.profile(), &defaults());
    edit.set("plan.find", ctrl(KeyS)).unwrap();
    keys.apply_and_save(&mut h.input, edit.clone(), &file.0, |_| Some(SAVE))
        .unwrap();
    assert_eq!(ShortcutProfile::load(&file.0).unwrap(), edit);
    h.start(keys.map(), 0);
    assert_eq!(h.mapped(keys.map(), press(KeyF), 1), Ui);
    assert_eq!(h.mapped(keys.map(), press(KeyS), 2), Ui);
    assert_eq!((h.view.model().saves, h.view.model().searches), (1, 1));
}

#[cfg(windows)]
#[test]
fn locked_destination_preserves_pending_action_map_and_previous_file() {
    use std::os::windows::fs::OpenOptionsExt;
    let file = Fixture::new();
    let mut h = Host::new();
    let mut keys = catalog();
    keys.apply_and_save(&mut h.input, defaults(), &file.0, |_| None)
        .unwrap();
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&file.0)
        .unwrap();
    h.start(keys.map(), 0);
    assert!(matches!(
        keys.apply_and_save(&mut h.input, ShortcutProfile::default(), &file.0, |_| None),
        Err(Error::File(ProfileError::Io(_)))
    ));
    assert_eq!(h.input.shortcut_deadline(), Some(TIMEOUT));
    assert_eq!(h.mapped(keys.map(), press(KeyF), 1), Ui);
    assert_eq!(h.view.model().searches, 1);
    assert_eq!(keys.profile(), &defaults());
    drop(lock);
    assert_eq!(ShortcutProfile::load(&file.0).unwrap(), defaults());
    assert_eq!(fs::read_dir(file.0.parent().unwrap()).unwrap().count(), 1);
    keys.apply_and_save(&mut h.input, ShortcutProfile::default(), &file.0, |_| None)
        .unwrap();
    assert!(
        ShortcutProfile::load(&file.0)
            .unwrap()
            .bindings()
            .is_empty()
    );
}

#[test]
fn failed_write_and_scope_collision_do_not_cancel_the_working_prefix() {
    let file = Fixture::new();
    let mut h = Host::new();
    let mut keys = catalog();
    keys.register_in("other", "other.find", Edit::Find).unwrap();
    let mut p = defaults();
    p.set("other.find", ctrl(KeyD)).unwrap();
    keys.apply(&mut h.input, p.clone(), |scope| {
        (scope == "layers").then_some(SAVE)
    })
    .unwrap();
    h.start(keys.map(), 0);
    assert!(matches!(
        keys.remount(&mut h.input, |_| Some(SAVE)),
        Err(Error::ScopeCollision(SAVE))
    ));
    let directory = file.0.parent().unwrap();
    assert!(matches!(
        keys.apply_and_save(&mut h.input, ShortcutProfile::default(), directory, |_| {
            None
        }),
        Err(Error::File(ProfileError::NotRegularFile))
    ));
    assert_eq!(keys.profile(), &p);
    assert_eq!(h.input.shortcut_deadline(), Some(TIMEOUT));
    assert_eq!(h.mapped(keys.map(), press(KeyF), 1), Ui);
    assert!(h.view.focus(SAVE));
    assert_eq!(h.mapped(keys.map(), press(KeyS), 2), Ui);
    assert_eq!(h.mapped(keys.map(), press(KeyD), 3), Consumed);
    assert_eq!(h.view.model().searches, 2);
}

#[test]
fn applying_a_remap_during_composition_or_altgr_cannot_turn_text_into_a_command() {
    let mut h = Host::new();
    let mut keys = catalog();
    let mut p = defaults();
    p.set("plan.save", bare(KeyQ)).unwrap();
    h.notify(
        keys.map(),
        WindowEvent::Ime(Ime::Preedit("東京".into(), None)),
        0,
    );
    keys.apply(&mut h.input, p.clone(), |_| None).unwrap();
    assert_eq!(h.mapped(keys.map(), press(KeyQ), 1), Consumed);
    h.notify(keys.map(), WindowEvent::Ime(Ime::Commit("東京".into())), 2);
    h.mapped(keys.map(), press(AltRight), 3);
    keys.apply(&mut h.input, p, |_| None).unwrap();
    assert_eq!(
        h.mapped(
            keys.map(),
            KeyStroke {
                text: Some("@"),
                ..press(KeyQ)
            },
            4
        ),
        Consumed
    );
    h.mapped(keys.map(), release(AltRight), 5);
    assert_eq!(h.mapped(keys.map(), repeat(KeyQ), 6), Consumed);
    assert_eq!(h.mapped(keys.map(), press(KeyQ), 7), Ui);
    assert_eq!(h.view.model().saves, 1);
    assert!(h.frame(1).is_empty());
}

#[test]
fn registry_rejects_numeric_ids_duplicate_names_and_excess_commands() {
    let mut keys = ShortcutRegistry::new(TIMEOUT).unwrap();
    assert!(matches!(
        keys.register("123", Edit::Save),
        Err(Error::InvalidCommand)
    ));
    assert!(matches!(
        keys.register_in("42", "layer", Edit::Save),
        Err(Error::InvalidScope)
    ));
    keys.register("layer", Edit::Save).unwrap();
    assert!(
        matches!(keys.register_in("tools","layer",Edit::Find),Err(Error::DuplicateCommand(name)) if name=="layer")
    );
    for id in 1..MAX_SHORTCUTS {
        keys.register(&format!("cmd.{id}"), Edit::Save).unwrap();
    }
    assert!(matches!(
        keys.register("extra", Edit::Save),
        Err(Error::Shortcut(ShortcutError::Full))
    ));
}
