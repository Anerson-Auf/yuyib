use super::*;
use KeyCode::*;
use ModifiersState as Mods;
use TextInputResponse::{ClipboardRejected, Copied, Ignored, Updated};
use std::time::Duration;
use yuyib_input::{KeyChord, ShortcutMap, ShortcutScope::Window};
use yuyib_ui_text::clipboard::MemoryClipboard;

fn select_all(host: &mut Host) {
    host.mods(Mods::CONTROL);
    assert!(matches!(host.key(stroke(KeyA, Some("ф"))), Text(Updated)));
}

fn repeat(code: KeyCode) -> KeyStroke<'static> {
    KeyStroke {
        repeat: true,
        ..stroke(code, Some("м"))
    }
}

#[test]
fn a_repeat_after_focus_moves_cannot_insert_text_or_erase_the_new_owner() {
    let Host { mut field, .. } = Host::new();
    field.replace_selection("имя");
    field.route_stroke(stroke(Home, None));
    field.route_stroke(stroke(KeyV, None));
    field.set_focused(false);
    field.set_focused(true);
    for code in [KeyV, Delete] {
        assert!(matches!(field.route_stroke(repeat(code)), (Ignored, true)));
        assert_eq!(field.editor().text(), "имя");
    }
}

#[test]
fn clipboard_aliases_use_physical_keys_and_do_not_repeat_after_modifier_changes() {
    let mut host = Host::new();
    let board = Arc::new(MemoryClipboard::new(32));
    host.field.set_clipboard(Some(board.clone()));
    host.field.replace_selection("Ж");
    for (mods, code) in [
        (Mods::CONTROL, KeyC),
        (Mods::CONTROL, Insert),
        (Mods::empty(), Copy),
    ] {
        board.write("old").unwrap();
        select_all(&mut host);
        host.mods(mods);
        assert!(matches!(host.key(stroke(code, Some("с"))), Text(Copied)));
        assert_eq!(board.read(32).unwrap(), "Ж".as_bytes());
        board.write("new").unwrap();
        host.key(repeat(code));
        assert_eq!(board.read(32).unwrap(), b"new");
    }
    for (mods, code) in [
        (Mods::CONTROL, KeyX),
        (Mods::SHIFT, Delete),
        (Mods::empty(), Cut),
    ] {
        select_all(&mut host);
        host.mods(mods);
        assert!(matches!(host.key(stroke(code, Some("ч"))), Text(Updated)));
        assert_eq!(host.field.editor().text(), "");
        assert_eq!(board.read(32).unwrap(), "Ж".as_bytes());
        host.mods(Mods::CONTROL);
        host.key(stroke(KeyZ, None));
        assert_eq!(host.field.editor().text(), "Ж");
    }
    for (mods, code) in [
        (Mods::CONTROL, KeyV),
        (Mods::CONTROL | Mods::SHIFT, KeyV),
        (Mods::SHIFT, Insert),
        (Mods::empty(), Paste),
    ] {
        select_all(&mut host);
        host.mods(mods);
        board.write("ввод").unwrap();
        assert!(matches!(host.key(stroke(code, Some("м"))), Text(Updated)));
        board.write("again").unwrap();
        host.key(repeat(code));
        host.mods(Mods::empty());
        host.key(repeat(code));
        assert_eq!(host.field.editor().text(), "ввод");
    }
    host.mods(Mods::CONTROL | Mods::ALT);
    host.key(stroke(KeyV, Some("€")));
    host.mods(Mods::SUPER);
    host.key(stroke(KeyV, Some("v")));
    assert_eq!(host.field.editor().text(), "ввод€");
    assert_eq!(host.view.model().saves, 0);
}

#[test]
fn shift_delete_release_cannot_turn_a_cut_into_forward_deletion() {
    let mut host = Host::new();
    let board = Arc::new(MemoryClipboard::new(32));
    host.field.set_clipboard(Some(board.clone()));
    host.field.replace_selection("а👩‍💻б");
    host.key(stroke(Home, None));
    host.mods(Mods::SHIFT);
    host.key(stroke(ArrowRight, None));
    assert!(matches!(host.key(stroke(Delete, None)), Text(Updated)));
    assert_eq!(board.read(32).unwrap(), "а".as_bytes());
    host.key(repeat(Delete));
    host.mods(Mods::empty());
    host.key(repeat(Delete));
    assert_eq!(host.field.editor().text(), "👩‍💻б");
    host.key(stroke(Delete, None));
    assert_eq!(host.field.editor().text(), "б");
    host.key(repeat(Delete));
    assert_eq!(host.field.editor().text(), "");
}

#[test]
fn first_focus_owns_transfers_even_on_rejection_and_yields_to_modal_and_profile() {
    let mut host = Host::new();
    let mut profile = InputProfile::default();
    profile.bind(InputControl::Key(Paste), "canvas").unwrap();
    host.input.replace_profile(profile);
    let mut map = ShortcutMap::new(Duration::from_secs(1)).unwrap();
    for code in [KeyC, KeyX, KeyV] {
        map.bind(Window, KeyChord::new(code, Mods::CONTROL), Edit::Save)
            .unwrap();
    }
    let route = |host: &mut Host, key| {
        host.input
            .route_shortcut_key(key, &mut host.view, &mut host.field, &map, Duration::ZERO)
            .unwrap()
    };
    let mut states = <_>::default();
    host.mods(Mods::CONTROL);
    assert!(matches!(
        route(&mut host, stroke(KeyV, None)),
        Text(ClipboardRejected(ClipboardError::Unavailable))
    ));
    let board = Arc::new(MemoryClipboard::new(32));
    board.write("из буфера").unwrap();
    host.field.set_clipboard(Some(board.clone()));
    host.field.set_clipboard_export_allowed(false);
    assert!(matches!(
        route(&mut host, stroke(KeyV, None)),
        Text(Updated)
    ));
    select_all(&mut host);
    for code in [KeyC, KeyX] {
        assert!(matches!(
            route(&mut host, stroke(code, None)),
            Text(ClipboardRejected(ClipboardError::ExportDisabled))
        ));
    }
    host.event(WindowEvent::Ime(Ime::Enabled));
    host.event(WindowEvent::Ime(Ime::Preedit("仮".into(), None)));
    for code in [KeyC, KeyX, KeyV] {
        assert!(matches!(
            route(&mut host, stroke(code, None)),
            Text(Ignored)
        ));
    }
    assert_eq!(host.field.editor().display_text(), "仮");
    assert!(host.view.focus(MENU));
    assert!(host.view.navigate(Navigation::Down).unwrap());
    assert!(matches!(route(&mut host, stroke(KeyV, None)), Consumed));
    assert!(!host.field.editor().is_focused());
    assert_eq!(host.field.editor().text(), "из буфера");
    assert_eq!(host.view.model().saves, 0);
    host.mods(Mods::empty());
    assert!(matches!(route(&mut host, stroke(Escape, None)), Ui));
    host.mods(Mods::CONTROL);
    assert!(matches!(route(&mut host, stroke(KeyV, None)), Ui));
    assert_eq!(host.view.model().saves, 1);
    host.mods(Mods::empty());
    host.key(stroke(Escape, None));
    assert_eq!(host.input.emit_frame(&mut states, 1), []);
    assert!(matches!(route(&mut host, stroke(Paste, None)), Profile));
    assert!(host.input.emit_frame(&mut states, 2)[0].value.is_active());
    host.field.set_focused(true);
    board.write("new").unwrap();
    assert!(matches!(route(&mut host, repeat(Paste)), Consumed));
    assert!(!host.input.emit_frame(&mut states, 3)[0].value.is_active());
    for key in [
        KeyStroke {
            synthetic: true,
            ..stroke(Paste, None)
        },
        KeyStroke {
            state: ElementState::Released,
            ..stroke(Paste, None)
        },
    ] {
        assert!(matches!(route(&mut host, key), Consumed));
    }
    assert_eq!(host.field.editor().text(), "из буфера");
    assert!(matches!(
        route(&mut host, stroke(Paste, None)),
        Text(Updated)
    ));
    assert_eq!(host.field.editor().text(), "new");
    assert_eq!(host.input.emit_frame(&mut states, 4), []);
}
