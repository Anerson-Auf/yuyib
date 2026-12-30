use super::*;
use TextAffinity::{After, Before};

fn focused(text: &str) -> TextEditor {
    let mut field = TextEditor::new(text, TextEditLimits::default()).unwrap();
    field.set_focused(true);
    field
}

#[test]
fn deletion_and_selection_use_extended_graphemes() {
    for unit in ["ё", "е\u{301}", "👩‍💻", "👍🏽", "🇦🇲", "प्र", "\n"] {
        let input = format!("я{unit}z");
        let mut field = focused(&input);
        let end = 2 + unit.len();
        for byte in 3..end {
            assert_eq!(
                field.select(TextSelection::caret(byte, After)),
                Err(TextEditError::InvalidSelection)
            );
        }
        field.select(TextSelection::caret(end, Before)).unwrap();
        field.backspace().unwrap();
        assert_eq!(field.text(), "яz");
        assert!(field.undo());
        assert_eq!(field.text(), input);
        assert_eq!(field.selection().head, end);
        field.select(TextSelection::caret(2, After)).unwrap();
        field.delete_forward().unwrap();
        assert_eq!(field.text(), "яz");
        assert!(!field.redo());
    }
}

#[test]
fn editing_can_join_neighbouring_emoji() {
    let mut field = focused("👩💻");
    field.select(TextSelection::caret(4, After)).unwrap();
    field.replace_selection("\u{200d}").unwrap();
    assert_eq!(field.selection().head, field.text().len());
    field.backspace().unwrap();
    assert_eq!(field.text(), "");
    field.backspace().unwrap();
    field.delete_forward().unwrap();
    assert!(field.undo());
    assert_eq!(field.text(), "👩‍💻");
}

#[test]
fn preedit_replaces_only_the_preview_then_commits_as_one_step() {
    let mut field = focused("аёжб");
    let selection = TextSelection {
        anchor: 6,
        head: 2,
        affinity: After,
    };
    field.select(selection).unwrap();
    field.set_preedit("候補", Some((0, 3))).unwrap();
    assert_eq!(field.text(), "аёжб");
    assert_eq!(field.display_text(), "а候補б");
    assert_eq!(field.marked_range(), Some(2..8));
    assert_eq!(field.display_selection().unwrap().range(), 2..5);
    for cursor in [(1, 3), (0, usize::MAX)] {
        assert_eq!(
            field.set_preedit("候", Some(cursor)),
            Err(TextEditError::InvalidPreeditCursor)
        );
        assert_eq!(field.display_text(), "а候補б");
    }
    field.set_preedit("案", None).unwrap();
    assert!(field.display_selection().is_none());
    field.cancel_preedit();
    assert_eq!(field.selection(), selection);
    assert!(!field.undo());
    field.set_preedit("あ", Some((3, 3))).unwrap();
    field.replace_selection("愛").unwrap();
    assert_eq!(field.text(), "а愛б");
    assert_eq!(field.selection().head, 5);
    assert!(field.marked_range().is_none());
    assert!(field.undo());
    assert_eq!(field.selection(), selection);
    assert_eq!(field.text(), "аёжб");
    assert!(!field.undo());
    assert!(field.redo());
    assert_eq!(field.text(), "а愛б");
}

#[test]
fn an_ime_cursor_inside_a_grapheme_still_has_a_visible_stop() {
    let mut field = focused("я");
    field.set_preedit("е\u{301}", Some((2, 2))).unwrap();
    assert_eq!(field.display_selection().unwrap().head, "яе\u{301}".len());
    assert_eq!(field.selection().head, "я".len());
    assert_eq!(field.marked_range(), Some(2..6));
}

#[test]
fn cancelled_edits_cannot_be_redone_after_refocusing() {
    let mut field = focused("я");
    field.replace_selection("зык").unwrap();
    assert!(field.undo());
    field.cancel_edit();
    field.set_focused(true);
    assert!(!field.redo());
    assert_eq!(field.text(), "я");
}

#[test]
fn byte_line_and_history_budgets_are_atomic() {
    let limits = TextEditLimits {
        max_bytes: 5,
        max_lines: 2,
        max_history: 2,
    };
    let mut field = TextEditor::new("ё", limits).unwrap();
    field.set_focused(true);
    field.replace_selection("\r\nж").unwrap();
    assert_eq!(field.text(), "ё\nж");
    field
        .select(TextSelection {
            anchor: 5,
            head: 3,
            affinity: After,
        })
        .unwrap();
    let before = field.selection();
    assert_eq!(
        field.set_preedit("ёж", None),
        Err(TextEditError::TooManyBytes)
    );
    assert_eq!(
        field.replace_selection("ёж"),
        Err(TextEditError::TooManyBytes)
    );
    assert_eq!(
        field.replace_selection("\n"),
        Err(TextEditError::TooManyLines)
    );
    assert_eq!(
        field.replace_selection("\0"),
        Err(TextEditError::ControlCharacter)
    );
    assert_eq!(field.selection(), before);
    assert_eq!(field.text(), "ё\nж");
    field.replace_selection("я").unwrap();
    field.backspace().unwrap();
    assert!(field.undo());
    assert!(field.undo());
    assert_eq!(field.text(), "ё\nж");
    assert_eq!(field.selection(), before);
    assert!(!field.undo());
    assert!(field.replace_selection("abc").is_err());
    assert!(field.redo());
    assert_eq!(field.text(), "ё\nя");
    assert!(TextEditor::new("абв", limits).is_err());
    assert!(
        TextEditor::new(
            "",
            TextEditLimits {
                max_lines: 0,
                ..limits
            }
        )
        .is_err()
    );
}

#[test]
fn focus_cancel_and_accept_work_without_history() {
    let mut field = TextEditor::new(
        "",
        TextEditLimits {
            max_history: 0,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(field.replace_selection("a"), Err(TextEditError::Unfocused));
    field.set_focused(true);
    field.replace_selection("a").unwrap();
    field.set_focused(true);
    assert!(!field.undo());
    field.cancel_edit();
    assert!(!field.is_focused());
    assert_eq!(field.text(), "");
    field.set_focused(true);
    field.replace_selection("я").unwrap();
    field.set_preedit("あ", None).unwrap();
    field.set_focused(false);
    assert!(field.display_selection().is_none());
    assert_eq!(field.display_text(), "я");
    assert_eq!(field.set_preedit("b", None), Err(TextEditError::Unfocused));
}

#[cfg(windows)]
#[test]
fn arrows_keep_visual_column_and_direction_across_wraps() {
    use crate::{FontSource, TextEngine, TextLayoutOptions, TextLimits, TextWrap};
    use TextMovement::*;
    let font = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap())
        .join("Fonts")
        .join("segoeui.ttf");
    let mut engine =
        TextEngine::from_source(FontSource::file(font), TextLimits::default()).unwrap();
    let width = engine
        .shape("ЖЖЖ", Default::default())
        .unwrap()
        .metrics()
        .width;
    let mut field = focused("ЖЖЖЖ\nЖЖЖ");
    let shaped = engine
        .shape(
            field.text(),
            TextLayoutOptions {
                max_width: Some(width + 0.5),
                wrap: TextWrap::Glyph,
                ..Default::default()
            },
        )
        .unwrap();
    field.move_cursor(StartOfText, false, &shaped).unwrap();
    field.move_cursor(Right, false, &shaped).unwrap();
    field.move_cursor(Right, false, &shaped).unwrap();
    field.move_cursor(Down, true, &shaped).unwrap();
    assert_eq!(field.selection().range(), 4..8);
    field.move_cursor(Down, true, &shaped).unwrap();
    assert_eq!(field.selection().range(), 4..13);
    field.move_cursor(Up, false, &shaped).unwrap();
    field.move_cursor(Home, false, &shaped).unwrap();
    assert_eq!(field.selection(), TextSelection::caret(6, After));
    field.move_cursor(Left, false, &shaped).unwrap();
    assert_eq!(field.selection(), TextSelection::caret(6, Before));
    field.move_cursor(Home, false, &shaped).unwrap();
    assert_eq!(field.selection().head, 0);
    field.move_cursor(End, true, &shaped).unwrap();
    assert_eq!(field.selection().range(), 0..6);

    let mut rtl = focused("אב");
    let shaped = engine.shape(rtl.text(), Default::default()).unwrap();
    rtl.move_cursor(Right, false, &shaped).unwrap();
    assert_eq!(rtl.selection().head, 2);
    rtl.move_cursor(Left, false, &shaped).unwrap();
    assert_eq!(rtl.selection().head, 4);
}
