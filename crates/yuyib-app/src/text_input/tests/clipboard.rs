use super::*;
use TextInputResponse::{ClipboardRejected, Copied, Ignored, LayoutRejected, Rejected, Updated};
use std::sync::atomic::{AtomicUsize, Ordering};
use yuyib_ui_text::{
    TextSelection,
    clipboard::{ClipboardAction::*, MemoryClipboard},
};

struct Probe {
    payload: Result<Vec<u8>, ClipboardError>,
    reads: AtomicUsize,
    writes: AtomicUsize,
}

impl Probe {
    fn new(payload: Result<Vec<u8>, ClipboardError>) -> Arc<Self> {
        Arc::new(Self {
            payload,
            reads: AtomicUsize::new(0),
            writes: AtomicUsize::new(0),
        })
    }

    fn calls(&self) -> (usize, usize) {
        (
            self.reads.load(Ordering::Relaxed),
            self.writes.load(Ordering::Relaxed),
        )
    }
}

impl TextClipboard for Probe {
    fn read(&self, _: usize) -> Result<Vec<u8>, ClipboardError> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.payload.clone() // Intentionally ignores the requested limit.
    }

    fn write(&self, _: &str) -> Result<(), ClipboardError> {
        self.writes.fetch_add(1, Ordering::Relaxed);
        Err(ClipboardError::WriteFailed)
    }
}

fn select_backwards(field: &mut NativeTextInput, head: usize, anchor: usize) -> TextSelection {
    let selection = TextSelection {
        head,
        anchor,
        affinity: TextAffinity::After,
    };
    assert!(matches!(
        field.apply(|editor| editor.select(selection)),
        Updated
    ));
    selection
}

#[test]
fn shift_delete_without_a_clipboard_never_deletes_the_selection_or_next_grapheme() {
    let mut field = input("имя", TextEditLimits::default(), TextLimits::default());
    modifiers(&mut field, ModifiersState::CONTROL);
    press(&mut field, KeyCode::KeyA, None);
    let selected = field.editor().selection();
    modifiers(&mut field, ModifiersState::SHIFT);
    assert!(matches!(
        press(&mut field, KeyCode::Delete, None),
        ClipboardRejected(ClipboardError::Unavailable)
    ));
    assert_eq!(field.editor().text(), "имя");
    assert_eq!(field.editor().selection(), selected);
    modifiers(&mut field, ModifiersState::empty());
    press(&mut field, KeyCode::Home, None);
    modifiers(&mut field, ModifiersState::SHIFT);
    press(&mut field, KeyCode::Delete, None);
    assert_eq!(field.editor().text(), "имя");
    assert!(!field.editor().clone().undo());
}

#[test]
fn logical_order_crlf_emoji_and_reverse_selection_survive_one_cut_and_paste() {
    let shared = Arc::new(MemoryClipboard::new(64));
    let selected = "א\u{5b7}ב е\u{301}\n👩‍💻";
    let text = format!("[{selected}]");
    let mut source = input(&text, TextEditLimits::default(), TextLimits::default());
    source.set_clipboard(Some(shared.clone()));
    let original = select_backwards(&mut source, 1, text.len() - 1);
    assert!(matches!(source.clipboard_action(Copy), Copied));
    assert_eq!(shared.read(64).unwrap(), selected.as_bytes());
    assert_eq!(source.editor().selection(), original);
    assert!(!source.editor().clone().undo());
    assert!(matches!(source.clipboard_action(Cut), Updated));
    assert_eq!(source.editor().text(), "[]");
    assert_eq!(source.editor().selection().range(), 1..1);
    let mut history = source.editor().clone();
    assert!(history.undo());
    assert_eq!(history.text(), text);
    assert_eq!(history.selection(), original);
    assert!(!history.undo());
    assert!(history.redo());
    assert_eq!(history.text(), "[]");
    assert!(!history.redo());
    source.set_focused(false);

    shared.write(&selected.replace('\n', "\r\n")).unwrap();
    let mut target = input("замена", TextEditLimits::default(), TextLimits::default());
    target.set_clipboard(Some(shared));
    let old = select_backwards(&mut target, 0, "замена".len());
    assert!(matches!(target.clipboard_action(Paste), Updated));
    assert_eq!(target.editor().text(), selected);
    assert_eq!(target.editor().selection().head, selected.len());
    let mut history = target.editor().clone();
    assert!(history.undo());
    assert_eq!(history.text(), "замена");
    assert_eq!(history.selection(), old);
    assert!(!history.undo());
    assert!(history.redo());
    assert_eq!(history.text(), selected);
    assert!(!history.redo());
    assert_eq!(source.editor().text(), "[]");
}

#[test]
fn paste_that_joins_graphemes_moves_past_the_suffix_and_respects_disabled_history() {
    let clipboard = Arc::new(MemoryClipboard::new(3));
    clipboard.write("\u{200d}").unwrap();
    let mut field = input(
        "👩-💻",
        TextEditLimits {
            max_bytes: "👩‍💻".len(),
            max_lines: 1,
            max_history: 0,
        },
        TextLimits::default(),
    );
    field.set_clipboard(Some(clipboard));
    select_backwards(&mut field, 4, 5);
    assert!(matches!(field.clipboard_action(Paste), Updated));
    assert_eq!(field.editor().text(), "👩‍💻");
    assert_eq!(field.editor().selection().head, "👩‍💻".len());
    assert!(!field.editor().clone().undo());
    press(&mut field, KeyCode::Backspace, None);
    assert_eq!(field.editor().text(), "");
}

#[test]
fn paste_rejected_by_the_selected_font_set_keeps_the_committed_selection() {
    use yuyib_ui_text::FontSet;

    let fonts = FontSet::new([font_source()], TextLimits::default().max_font_bytes).unwrap();
    let mut editor = TextEditor::new("Слой", TextEditLimits::default()).unwrap();
    editor.set_focused(true);
    editor.select_all().unwrap();
    let selection = editor.selection();
    let config = NativeUiTextConfig::new(FontSource::Set(fonts));
    let mut field = NativeTextInput::new(editor, config, bounds()).unwrap();
    let clipboard = Arc::new(MemoryClipboard::new(32));
    clipboard.write("ё\r\n\u{10ffff}\u{301}").unwrap();
    field.set_clipboard(Some(clipboard));
    let caret = field.caret();
    assert!(matches!(
        field.clipboard_action(Paste),
        LayoutRejected(TextError::MissingGlyph { text_range, face_count: 1 }) if text_range == (3..9)
    ));
    assert_eq!(field.editor().selection(), selection);
    assert_eq!(field.editor().text(), "Слой");
    assert_eq!(field.caret(), caret);
    assert!(!field.editor().clone().undo());
}

#[test]
fn failed_transfers_preserve_both_history_directions_caret_and_scroll() {
    let mut field = input(
        "я",
        TextEditLimits {
            max_lines: 1,
            max_bytes: 8,
            max_history: 2,
        },
        TextLimits {
            max_glyphs: 3,
            ..TextLimits::default()
        },
    );
    field
        .set_bounds(Rect {
            size: Size::new(24, 50),
            ..bounds()
        })
        .unwrap();
    field.replace_selection("Ж");
    field.replace_selection("Q");
    field.apply(|editor| {
        assert!(editor.undo());
        Ok(())
    });
    let selected = select_backwards(&mut field, 2, 4);
    let caret = field.caret();
    let scroll = field.scroll;
    assert!(scroll[0] > 0.0);
    let verify = |field: &NativeTextInput| {
        assert_eq!(field.editor().text(), "яЖ");
        assert_eq!(field.editor().selection(), selected);
        assert_eq!(field.caret(), caret);
        assert_eq!(field.scroll, scroll);
        let mut history = field.editor().clone();
        assert!(history.undo());
        assert_eq!(history.text(), "я");
        assert!(!history.undo());
        assert!(history.redo());
        assert_eq!(history.selection(), selected);
        assert!(history.redo());
        assert_eq!(history.text(), "яЖQ");
        assert!(!history.redo());
    };
    let refused = Probe::new(Err(ClipboardError::ReadFailed));
    field.set_clipboard(Some(refused.clone()));
    for action in [Copy, Cut] {
        assert!(matches!(
            field.clipboard_action(action),
            ClipboardRejected(ClipboardError::WriteFailed)
        ));
        verify(&field);
    }
    assert!(matches!(
        field.clipboard_action(Paste),
        ClipboardRejected(ClipboardError::ReadFailed)
    ));
    assert_eq!(refused.calls(), (1, 2));
    verify(&field);
    let mut paste = |bytes: &[u8]| {
        let probe = Probe::new(Ok(bytes.to_vec()));
        field.set_clipboard(Some(probe.clone()));
        let result = field.clipboard_action(Paste);
        assert_eq!(probe.calls(), (1, 0));
        verify(&field);
        result
    };
    assert!(matches!(paste(b""), Ignored));
    assert!(matches!(
        paste(b"a\xff"),
        ClipboardRejected(ClipboardError::InvalidUtf8 { valid_up_to: 1 })
    ));
    assert!(matches!(
        paste(b"1234567\r\n"),
        ClipboardRejected(ClipboardError::TooManyBytes { limit: 8 })
    ));
    assert!(matches!(
        paste(b"1234567"),
        Rejected(TextEditError::TooManyBytes)
    ));
    assert!(matches!(
        paste(b"\r\n"),
        Rejected(TextEditError::TooManyLines)
    ));
    assert!(matches!(
        paste(b"a\0"),
        Rejected(TextEditError::ControlCharacter)
    ));
    assert!(matches!(
        paste(b"abc"),
        LayoutRejected(TextError::TooManyGlyphs { limit: 3 })
    ));
    assert!(matches!(
        field.clipboard_action(Copy),
        ClipboardRejected(ClipboardError::WriteFailed)
    ));
    verify(&field);
}

#[test]
fn field_policy_and_ime_prevent_adapter_calls_and_do_not_clear_selections() {
    let mut field = input("東京", TextEditLimits::default(), TextLimits::default());
    let probe = Probe::new(Ok(b"ok".to_vec()));
    field.set_clipboard(Some(probe.clone()));
    for action in [Copy, Cut] {
        assert!(matches!(field.clipboard_action(action), Ignored));
    }
    let selected = select_backwards(&mut field, 0, 6);
    field.set_clipboard_export_allowed(false);
    field.set_clipboard(None);
    field.set_clipboard(Some(probe.clone()));
    for action in [Copy, Cut] {
        assert!(matches!(
            field.clipboard_action(action),
            ClipboardRejected(ClipboardError::ExportDisabled)
        ));
    }
    assert_eq!(field.editor().selection(), selected);
    field.set_clipboard_export_allowed(true);
    field.handle_window_event(&WindowEvent::Ime(Ime::Enabled));
    field.handle_window_event(&WindowEvent::Ime(Ime::Preedit("仮".into(), Some((3, 0)))));
    for action in [Copy, Cut, Paste] {
        assert!(matches!(field.clipboard_action(action), Ignored));
    }
    assert_eq!(field.editor().display_text(), "仮");
    assert_eq!(field.editor().selection(), selected);
    assert_eq!(field.editor().display_selection().unwrap().head, 0);
    field.handle_window_event(&WindowEvent::Focused(false));
    assert!(matches!(field.set_focused(true), Ignored));
    field.handle_window_event(&WindowEvent::Ime(Ime::Commit("仮".into())));
    for focused in [false, true] {
        field.handle_window_event(&WindowEvent::Focused(focused));
        for action in [Copy, Cut, Paste] {
            assert!(matches!(field.clipboard_action(action), Ignored));
        }
    }
    assert_eq!(probe.calls(), (0, 0));
    assert_eq!(field.editor().text(), "東京");
    field.set_focused(true);
    field.set_clipboard_export_allowed(false);
    assert!(matches!(field.clipboard_action(Paste), Updated));
    assert_eq!(field.editor().text(), "ok");
    assert_eq!(probe.calls(), (1, 0));
}
