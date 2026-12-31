use super::*;
use crate::{InputProfile, profile::controls::KEYS};
use winit::keyboard::KeyCode::*;

const CTRL: ModifiersState = ModifiersState::CONTROL;
const GOLDEN: &[u8] = b"yuyib.shortcuts 1\n\
layers.find C+key.KeyK C+S+key.KeyF\n\
plan.save A+M+key.KeyS\n\
end 2 6c2eabba\n";

#[test]
fn canonical_snapshot_is_independent_of_device_profile_and_insertion_order() {
    let mut profile = ShortcutProfile::default();
    profile
        .set(
            "plan.save",
            KeyChord::new(KeyS, ModifiersState::ALT | ModifiersState::SUPER),
        )
        .unwrap();
    profile
        .set(
            "layers.find",
            [
                KeyChord::new(KeyK, CTRL),
                KeyChord::new(KeyF, CTRL | ModifiersState::SHIFT),
            ],
        )
        .unwrap();
    assert_eq!(profile.to_bytes(), GOLDEN);
    assert_eq!(ShortcutProfile::from_bytes(GOLDEN).unwrap(), profile);
    assert!(matches!(
        InputProfile::from_bytes(GOLDEN, &Default::default()),
        Err(ProfileError::Malformed(1))
    ));
    let device = InputProfile::default().to_bytes();
    assert!(matches!(
        ShortcutProfile::from_bytes(&device),
        Err(ShortcutProfileError::File(ProfileError::Malformed(1)))
    ));
    assert!(profile.unbind("layers.find"));
    assert!(!profile.unbind("layers.find"));
    assert!(profile.unbind("plan.save"));
    assert_eq!(profile.to_bytes(), b"yuyib.shortcuts 1\nend 0 753434b7\n");
    assert_eq!(
        ShortcutProfile::from_bytes(&profile.to_bytes()).unwrap(),
        ShortcutProfile::default()
    );
}

#[test]
fn truncation_extra_records_invalid_utf8_and_bad_checksum_are_errors() {
    for i in 0..GOLDEN.len() {
        assert!(
            ShortcutProfile::from_bytes(&GOLDEN[..i]).is_err(),
            "prefix {i}"
        );
        let mut damaged = GOLDEN.to_vec();
        damaged[i] ^= 1;
        assert!(ShortcutProfile::from_bytes(&damaged).is_err(), "byte {i}");
    }
    for tail in ["\n", "more", "end 2 6c2eabba\n"] {
        assert!(ShortcutProfile::from_bytes(&[GOLDEN, tail.as_bytes()].concat()).is_err());
    }
    let file_error = |bytes| match ShortcutProfile::from_bytes(bytes).unwrap_err() {
        ShortcutProfileError::File(error) => error,
        other => panic!("unexpected error {other}"),
    };
    assert!(matches!(
        file_error(b"yuyib.shortcuts 2\n"),
        ProfileError::UnsupportedVersion(2)
    ));
    assert!(matches!(
        file_error(b"yuyib.shortcuts 01\n"),
        ProfileError::Malformed(1)
    ));
    assert!(matches!(file_error(b"\xff"), ProfileError::InvalidUtf8(0)));
    assert!(matches!(
        file_error(b"yuyib.shortcuts 1\nend 1 753434b7\n"),
        ProfileError::Integrity
    ));
    assert!(matches!(
        file_error(b"yuyib.shortcuts 1\nend 0 753434b8\n"),
        ProfileError::Integrity
    ));
    assert!(matches!(
        file_error(&vec![0; MAX_PROFILE_BYTES + 1]),
        ProfileError::TooLarge
    ));
}

fn records(payload: &str, count: usize) -> Vec<u8> {
    let text = format!("yuyib.shortcuts 1\n{payload}");
    storage::finish(text, count)
}

#[test]
fn valid_checksum_does_not_authorize_bad_names_tokens_or_duplicate_commands() {
    for name in ["", "93", "layer name", "é", "a\0b", "..", &"x".repeat(65)] {
        let mut candidate = ShortcutProfile::default();
        assert!(matches!(
            candidate.set(name, KeyChord::new(KeyK, CTRL)),
            Err(ShortcutProfileError::InvalidCommand)
        ));
        assert!(candidate.bindings().is_empty());
    }
    for token in [
        "C+C+key.KeyK",
        "S+C+key.KeyF",
        "Control+key.KeyS",
        "key.keyK",
        "mouse.left",
        "key.Void",
        "C+",
        "key.KeyK\t",
        "",
    ] {
        let bytes = records(&format!("plan.save {token}\n"), 1);
        assert!(
            matches!(
                ShortcutProfile::from_bytes(&bytes),
                Err(ShortcutProfileError::InvalidStroke(2))
            ),
            "{token}"
        );
    }
    for token in [
        "C+A+key.KeyF",
        "key.Tab",
        "C+key.AltRight",
        "key.Convert",
        "key.KeyT key.Escape",
    ] {
        let bytes = records(&format!("plan.save {token}\n"), 1);
        assert!(
            matches!(
                ShortcutProfile::from_bytes(&bytes),
                Err(ShortcutProfileError::Shortcut(ShortcutError::Reserved(_)))
            ),
            "{token}"
        );
    }
    let duplicate = records("a key.KeyS\nb key.KeyB\na key.KeyA\n", 3);
    assert!(
        matches!(ShortcutProfile::from_bytes(&duplicate), Err(ShortcutProfileError::DuplicateCommand(name)) if name == "a")
    );
    let three = records("a key.KeyS key.KeyT key.KeyA\n", 1);
    assert!(matches!(
        ShortcutProfile::from_bytes(&three),
        Err(ShortcutProfileError::File(ProfileError::Malformed(2)))
    ));
}

#[test]
fn every_supported_physical_key_and_modifier_combination_round_trips() {
    let mut accepted = 0;
    for &code in KEYS {
        for mask in 0..16 {
            let mut modifiers = ModifiersState::empty();
            for (index, (flag, _)) in MODIFIERS.iter().enumerate() {
                if mask & (1 << index) != 0 {
                    modifiers.insert(*flag);
                }
            }
            let mut profile = ShortcutProfile::default();
            let stroke = KeyChord::new(code, modifiers);
            match profile.set("tool", stroke) {
                Ok(()) => {
                    let restored = ShortcutProfile::from_bytes(&profile.to_bytes()).unwrap();
                    assert_eq!(restored.bindings()["tool"], ShortcutKeys::from(stroke));
                    accepted += 1;
                }
                Err(ShortcutProfileError::Shortcut(ShortcutError::Reserved(key))) => {
                    assert_eq!(key, stroke)
                }
                Err(other) => panic!("unexpected error {other} for {stroke:?}"),
            }
        }
    }
    assert!(accepted > 1500);
}

#[test]
fn largest_records_fit_and_failed_edits_keep_the_old_assignment() {
    let mut candidate = ShortcutProfile::default();
    let chord = KeyChord::new(
        NumpadMemorySubtract,
        CTRL | ModifiersState::SHIFT | ModifiersState::SUPER,
    );
    for index in 0..MAX_SHORTCUTS {
        let name = format!("a{index:063}");
        assert_eq!(name.len(), MAX_ACTION_ID_BYTES);
        candidate.set(&name, [chord; 2]).unwrap();
    }
    let bytes = candidate.to_bytes();
    assert!((32_000..MAX_PROFILE_BYTES).contains(&bytes.len()));
    assert_eq!(ShortcutProfile::from_bytes(&bytes).unwrap(), candidate);
    assert!(matches!(
        candidate.set("extra", chord),
        Err(ShortcutProfileError::Shortcut(ShortcutError::Full))
    ));
    let first = format!("a{:063}", 0);
    assert!(
        candidate
            .set(&first, KeyChord::new(Tab, ModifiersState::empty()))
            .is_err()
    );
    assert_eq!(candidate.to_bytes(), bytes);
    candidate.set(&first, chord).unwrap();
    assert_eq!(candidate.bindings()[&first], ShortcutKeys::from(chord));

    let mut oversized = String::new();
    for index in 0..=MAX_SHORTCUTS {
        use fmt::Write as _;
        writeln!(oversized, "cmd{index} key.KeyF").unwrap();
    }
    assert!(matches!(
        ShortcutProfile::from_bytes(&records(&oversized, MAX_SHORTCUTS + 1)),
        Err(ShortcutProfileError::Shortcut(ShortcutError::Full))
    ));
}
