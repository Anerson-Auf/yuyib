use super::*;
use yuyib_platform::winit::{dpi::PhysicalPosition, event::DeviceId};
use yuyib_ui_text::accessibility::{
    AccessError, FIELD,
    accesskit::{Action, ActionData, ActionRequest, TreeId},
};
use yuyib_ui_text::{FontSource, TextAffinity, TextEditLimits, TextLimits};

mod atlas;
mod clipboard;
mod metrics;
mod routing;

pub(super) fn action(action: Action, value: Option<&str>) -> ActionRequest {
    ActionRequest {
        action,
        data: value.map(|s| ActionData::Value(s.into())),
        target_tree: TreeId::ROOT,
        target_node: FIELD,
    }
}

pub(super) fn bounds() -> Rect {
    Rect {
        origin: Point::new(47, 21),
        size: Size::new(220, 76),
    }
}

fn font_source() -> FontSource {
    let path = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap())
        .join("Fonts")
        .join("segoeui.ttf");
    FontSource::file(path)
}

pub(super) fn input(text: &str, limits: TextEditLimits, shape: TextLimits) -> NativeTextInput {
    let config = NativeUiTextConfig::new(font_source()).with_text_limits(shape);
    let mut field =
        NativeTextInput::new(TextEditor::new(text, limits).unwrap(), config, bounds()).unwrap();
    field.set_focused(true);
    field
}

fn press(field: &mut NativeTextInput, code: KeyCode, text: Option<&str>) -> TextInputResponse {
    field.handle_key(code.into(), ElementState::Pressed, text)
}

fn modifiers(field: &mut NativeTextInput, state: ModifiersState) {
    field.handle_window_event(&WindowEvent::ModifiersChanged(state.into()));
}

fn pointer(x: f64, y: f64) -> WindowEvent {
    WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(x, y),
    }
}

fn primary(state: ElementState) -> WindowEvent {
    WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        state,
        button: MouseButton::Left,
    }
}

#[test]
fn assistive_edit_reflows_like_keyboard_input_and_never_steals_window_focus() {
    let mut field = input("е\u{301}🚀漢", Default::default(), Default::default());
    let before = field.access_snapshot("Имя", bounds()).unwrap();
    assert_eq!(before.selection_utf16(), Some((5, 5)));
    let select = before.select_utf16(4, 0, TextAffinity::After).unwrap();
    field.handle_access_action(&before, &select).unwrap();
    let selected = field.access_snapshot("Имя", bounds()).unwrap();
    assert_eq!(selected.selection_utf16(), Some((4, 0)));
    assert_eq!(selected.selection_rects().len(), 1);
    let replacement = action(Action::ReplaceSelectedText, Some("字"));
    field.handle_access_action(&selected, &replacement).unwrap();
    assert_eq!(field.editor().text(), "字漢");
    assert!(matches!(
        field.handle_access_action(&selected, &replacement),
        Err(AccessError::StaleSnapshot)
    ));
    modifiers(&mut field, ModifiersState::CONTROL);
    press(&mut field, KeyCode::KeyZ, None);
    assert_eq!(field.editor().text(), "е\u{301}🚀漢");
    assert_eq!(field.editor().selection().head, 0);
    assert_eq!(field.editor().selection().anchor, 8);
    field.handle_window_event(&WindowEvent::Focused(false));
    let view = field.access_snapshot("Имя", bounds()).unwrap();
    let focus = action(Action::Focus, None);
    assert!(matches!(
        field.handle_access_action(&view, &focus),
        Err(AccessError::Edit(TextEditError::Unfocused))
    ));
    field.handle_window_event(&WindowEvent::Focused(true));
    field.handle_access_action(&view, &focus).unwrap();
    assert!(field.editor().is_focused());
}

#[test]
fn assistive_edits_preserve_selection_and_history_on_layout_failure() {
    let mut field = input(
        "ёж",
        Default::default(),
        TextLimits {
            max_glyphs: 2,
            ..Default::default()
        },
    );
    let before = field.access_snapshot("Имя", bounds()).unwrap();
    let set = action(Action::SetValue, Some("слово"));
    assert!(matches!(
        field.handle_access_action(&before, &set),
        Ok(TextInputResponse::LayoutRejected(
            TextError::TooManyGlyphs { .. }
        ))
    ));
    assert_eq!(field.editor().text(), "ёж");
    let set = action(Action::SetValue, Some("я"));
    field.handle_access_action(&before, &set).unwrap();
    modifiers(&mut field, ModifiersState::CONTROL);
    press(&mut field, KeyCode::KeyZ, None);
    assert_eq!(field.editor().text(), "ёж");
    assert_eq!(field.editor().selection().head, 4);
}

#[test]
fn ime_and_accessibility_share_scrolled_clip_and_late_commit_guard() {
    let mut field = input("", Default::default(), Default::default());
    field.handle_window_event(&WindowEvent::Ime(Ime::Enabled));
    let preview = "界\n".repeat(12) + "東京";
    let end = preview.len();
    field.handle_window_event(&WindowEvent::Ime(Ime::Preedit(
        preview,
        Some((end - 6, end)),
    )));
    assert!(field.scroll[1] > 0.0);
    let area = field.ime_area().unwrap();
    let clip = Rect {
        origin: Point::new(area.origin.x - 4, area.origin.y + 2),
        size: Size::new(5, 6),
    };
    let view = field.access_snapshot("Имя", clip).unwrap();
    assert_eq!(view.composition_utf16(), Some(0..26));
    assert_eq!(view.selection_utf16(), Some((24, 26)));
    assert!(
        view.selection_rects()
            .iter()
            .all(|r| r.width() <= 5.0 && r.height() <= 6.0)
    );
    let clipped = field.ime_area_with_clip(clip).unwrap();
    assert_eq!(clipped.size, Size::new(1, 6));
    assert_eq!(view.caret().unwrap().height(), 6.0);
    assert!(field.ime_area_with_clip(Rect::default()).is_none());
    assert!(matches!(
        field.handle_access_action(&view, &action(Action::SetValue, Some("x"))),
        Err(AccessError::Composing)
    ));
    assert!(matches!(
        field.handle_access_action(&view, &action(Action::Blur, None)),
        Ok(TextInputResponse::Blurred)
    ));
    field.set_focused(true);
    field.handle_window_event(&WindowEvent::Ime(Ime::Commit("東京".into())));
    assert_eq!(field.editor().text(), "");
}

#[test]
fn empty_ime_commit_drops_preview_without_deleting_the_selection() {
    let mut field = input("ёлка", Default::default(), Default::default());
    modifiers(&mut field, ModifiersState::CONTROL);
    press(&mut field, KeyCode::KeyA, None);
    field.handle_window_event(&WindowEvent::Ime(Ime::Enabled));
    field.handle_window_event(&WindowEvent::Ime(Ime::Preedit("案".into(), None)));
    field.handle_window_event(&WindowEvent::Ime(Ime::Commit(String::new())));
    assert_eq!(field.editor().display_text(), "ёлка");
    assert_eq!(field.editor().selection().range(), 0..8);
}

#[test]
fn hidden_cursor_keeps_ime_anchor_when_the_preview_joins_a_suffix() {
    let mut field = input("💻", Default::default(), Default::default());
    press(&mut field, KeyCode::Home, None);
    field.handle_window_event(&WindowEvent::Ime(Ime::Enabled));
    field.handle_window_event(&WindowEvent::Ime(Ime::Preedit("👩‍".into(), None)));
    assert_eq!(field.editor().display_text(), "👩‍💻");
    assert!(field.caret().is_none());
    assert!(field.ime_area().is_some());
}

#[test]
fn keyboard_replay_uses_text_for_input_and_physical_keys_for_shortcuts() {
    let mut field = input("", Default::default(), Default::default());
    press(&mut field, KeyCode::KeyF, Some("а"));
    field.handle_key(KeyCode::KeyF.into(), ElementState::Released, Some("а"));
    press(&mut field, KeyCode::KeyT, Some("е\u{301}"));
    press(&mut field, KeyCode::KeyZ, Some("я"));
    press(&mut field, KeyCode::ArrowLeft, None);
    modifiers(&mut field, ModifiersState::SHIFT);
    press(&mut field, KeyCode::ArrowLeft, None);
    assert_eq!(field.editor().selection().range(), 2..6);
    modifiers(&mut field, ModifiersState::empty());
    press(&mut field, KeyCode::KeyQ, Some("й"));
    assert_eq!(field.editor().text(), "айя");
    modifiers(&mut field, ModifiersState::CONTROL);
    press(&mut field, KeyCode::KeyZ, Some("я"));
    assert_eq!(field.editor().text(), "ае\u{301}я");
    assert_eq!(field.editor().selection().range(), 2..6);
    press(&mut field, KeyCode::KeyY, Some("н"));
    assert_eq!(field.editor().text(), "айя");
    press(&mut field, KeyCode::KeyA, Some("ф"));
    assert_eq!(field.editor().selection().range(), 0..6);
    modifiers(&mut field, ModifiersState::CONTROL | ModifiersState::ALT);
    press(&mut field, KeyCode::KeyE, Some("€"));
    assert_eq!(field.editor().text(), "€");
    modifiers(&mut field, ModifiersState::empty());
    press(&mut field, KeyCode::Enter, Some("\r"));
    assert_eq!(field.editor().text(), "€\n");
    modifiers(&mut field, ModifiersState::CONTROL);
    assert!(matches!(
        press(&mut field, KeyCode::Enter, Some("\r")),
        TextInputResponse::Submitted
    ));
    assert!(!field.editor().is_focused());
    assert_eq!(field.editor().text(), "€\n");
}

#[test]
fn word_shortcuts_preserve_backward_selection_and_redo() {
    let mut field = input("ёж   е\u{301}лка", Default::default(), Default::default());
    let end = field.editor().text().len();
    modifiers(&mut field, ModifiersState::CONTROL | ModifiersState::SHIFT);
    press(&mut field, KeyCode::ArrowLeft, None);
    assert_eq!(field.editor().selection().anchor, end);
    assert_eq!(field.editor().selection().head, "ёж   ".len());
    modifiers(&mut field, ModifiersState::empty());
    press(&mut field, KeyCode::Delete, None);
    assert_eq!(field.editor().text(), "ёж   ");
    modifiers(&mut field, ModifiersState::CONTROL);
    press(&mut field, KeyCode::KeyZ, Some("я"));
    assert_eq!(field.editor().selection().anchor, end);
    assert_eq!(field.editor().selection().head, "ёж   ".len());
    modifiers(&mut field, ModifiersState::CONTROL | ModifiersState::SHIFT);
    press(&mut field, KeyCode::KeyZ, Some("Я"));
    assert_eq!(field.editor().text(), "ёж   ");
    modifiers(&mut field, ModifiersState::CONTROL);
    press(&mut field, KeyCode::Home, None);
    press(&mut field, KeyCode::ArrowRight, None);
    assert_eq!(field.editor().selection().head, "ёж   ".len());
}

#[test]
fn ime_clear_before_commit_preserves_anchor_and_undo() {
    let mut field = input("ёж", Default::default(), Default::default());
    modifiers(&mut field, ModifiersState::CONTROL);
    press(&mut field, KeyCode::KeyA, Some("ф"));
    modifiers(&mut field, ModifiersState::empty());
    field.handle_window_event(&WindowEvent::Ime(Ime::Enabled));
    field.handle_window_event(&WindowEvent::Ime(Ime::Preedit("候補".into(), None)));
    assert!(field.caret().is_none());
    assert!(field.ime_area().is_some());
    press(&mut field, KeyCode::KeyA, Some("a"));
    assert_eq!(field.editor().text(), "ёж");
    assert_eq!(field.editor().display_text(), "候補");
    field.handle_window_event(&WindowEvent::Ime(Ime::Preedit("あ".into(), Some((3, 3)))));
    assert!(field.caret().is_some());
    field.handle_window_event(&WindowEvent::Ime(Ime::Preedit(String::new(), None)));
    field.handle_window_event(&WindowEvent::Ime(Ime::Commit("愛".into())));
    field.handle_window_event(&WindowEvent::Ime(Ime::Disabled));
    assert_eq!(field.editor().text(), "愛");
    modifiers(&mut field, ModifiersState::CONTROL);
    press(&mut field, KeyCode::KeyZ, None);
    assert_eq!(field.editor().text(), "ёж");
    assert_eq!(field.editor().selection().range(), 0..4);
}

#[test]
fn escape_blur_and_late_ime_do_not_leak_text() {
    let mut field = input("а", Default::default(), Default::default());
    press(&mut field, KeyCode::KeyB, Some("б"));
    field.handle_window_event(&WindowEvent::Ime(Ime::Enabled));
    field.handle_window_event(&WindowEvent::Ime(Ime::Preedit("é".into(), Some((2, 2)))));
    press(&mut field, KeyCode::Escape, None);
    field.handle_window_event(&WindowEvent::Ime(Ime::Commit("é".into())));
    assert_eq!(field.editor().display_text(), "аб");
    assert!(field.editor().is_focused());
    assert!(matches!(
        press(&mut field, KeyCode::Escape, None),
        TextInputResponse::Cancelled
    ));
    assert_eq!(field.editor().text(), "а");
    press(&mut field, KeyCode::Tab, Some("\t"));
    modifiers(&mut field, ModifiersState::CONTROL);
    field.handle_window_event(&WindowEvent::Ime(Ime::Enabled));
    field.handle_window_event(&WindowEvent::Ime(Ime::Preedit("x".into(), None)));
    field.handle_window_event(&WindowEvent::Focused(false));
    press(&mut field, KeyCode::Tab, None);
    press(&mut field, KeyCode::KeyA, Some("a"));
    assert!(field.ime_area().is_none());
    assert_eq!(field.editor().display_text(), "а");
    field.handle_window_event(&WindowEvent::Focused(true));
    press(&mut field, KeyCode::Tab, None);
    field.handle_window_event(&WindowEvent::Ime(Ime::Commit("x".into())));
    press(&mut field, KeyCode::KeyA, Some("a"));
    assert_eq!(field.editor().text(), "аa");
}

#[test]
fn drag_selects_in_translated_field_and_outside_click_blurs() {
    let mut field = input("е\u{301}ж", Default::default(), Default::default());
    field.set_focused(false);
    field.handle_window_event(&pointer(56.0, 32.0));
    field.handle_window_event(&primary(ElementState::Pressed));
    field.handle_window_event(&pointer(290.0, 32.0));
    field.handle_window_event(&primary(ElementState::Released));
    assert_eq!(field.editor().selection().range(), 0..6);
    field.handle_window_event(&pointer(0.0, 0.0));
    assert_eq!(field.editor().selection().range(), 0..6);
    press(&mut field, KeyCode::Delete, None);
    assert_eq!(field.editor().text(), "");
    assert_eq!(field.ime_area().unwrap().origin, field.content().origin);
    field.handle_window_event(&primary(ElementState::Pressed));
    assert!(!field.editor().is_focused());
    assert!(field.caret().is_none());
}

#[test]
fn single_line_accepts_enter_and_scrolls_to_reveal_both_ends() {
    let mut field = input(
        &"Ж".repeat(90),
        TextEditLimits {
            max_lines: 1,
            ..Default::default()
        },
        Default::default(),
    );
    assert!(field.scroll[0] > 0.0);
    assert!(field.content().contains(field.ime_area().unwrap().origin));
    press(&mut field, KeyCode::Home, None);
    assert_eq!(field.scroll[0], 0.0);
    assert!(matches!(
        field.replace_selection("x\n"),
        TextInputResponse::Rejected(TextEditError::TooManyLines)
    ));
    assert!(matches!(
        press(&mut field, KeyCode::Enter, Some("\r")),
        TextInputResponse::Submitted
    ));
}

#[test]
fn clicking_during_composition_invalidates_late_commit() {
    let mut field = input("ёж", Default::default(), Default::default());
    field.handle_window_event(&WindowEvent::Ime(Ime::Enabled));
    field.handle_window_event(&WindowEvent::Ime(Ime::Preedit("т".into(), Some((2, 2)))));
    field.handle_window_event(&pointer(55.0, 30.0));
    field.handle_window_event(&primary(ElementState::Pressed));
    field.handle_window_event(&primary(ElementState::Released));
    field.handle_window_event(&WindowEvent::Ime(Ime::Commit("т".into())));
    assert_eq!(field.editor().text(), "ёж");
    assert_eq!(field.editor().selection().head, 0);
}

#[test]
fn narrowing_a_preview_keeps_blur_and_escape_recoverable() {
    let mut field = input(
        "ЖЖЖ",
        Default::default(),
        TextLimits {
            max_lines: 1,
            ..Default::default()
        },
    );
    modifiers(&mut field, ModifiersState::CONTROL);
    press(&mut field, KeyCode::KeyA, None);
    modifiers(&mut field, ModifiersState::empty());
    field.handle_window_event(&WindowEvent::Ime(Ime::Enabled));
    field.handle_window_event(&WindowEvent::Ime(Ime::Preedit("Ж".into(), None)));
    let narrow = Rect {
        size: Size::new(32, 54),
        ..bounds()
    };
    assert!(matches!(
        field.set_bounds(narrow),
        Err(TextError::TooManyLines { .. })
    ));
    field.handle_window_event(&WindowEvent::Focused(false));
    assert!(!field.editor().is_focused());
    assert_eq!(field.editor().display_text(), "ЖЖЖ");
    field.handle_window_event(&WindowEvent::Focused(true));
    press(&mut field, KeyCode::Tab, None);
    field.replace_selection("Ж");
    assert!(field.set_bounds(narrow).is_err());
    press(&mut field, KeyCode::Escape, None);
    assert_eq!(field.editor().text(), "ЖЖЖ");
}

#[test]
fn hidden_preedit_cursor_keeps_candidate_inside_view_and_blur_resets_scroll() {
    let mut field = input(
        "",
        TextEditLimits {
            max_lines: 1,
            ..Default::default()
        },
        Default::default(),
    );
    field.handle_window_event(&WindowEvent::Ime(Ime::Enabled));
    field.handle_window_event(&WindowEvent::Ime(Ime::Preedit("Ж".repeat(60), None)));
    assert!(field.content().contains(field.ime_area().unwrap().origin));
    assert!(field.caret().is_none());
    field.handle_window_event(&WindowEvent::Focused(false));
    assert_eq!(field.scroll, [0.0, 0.0]);
}

#[test]
fn invalid_measurement_keeps_the_old_display_and_history() {
    let mut field = input(
        "ё",
        TextEditLimits {
            max_bytes: 8,
            ..Default::default()
        },
        TextLimits {
            max_glyphs: 2,
            ..Default::default()
        },
    );
    field.replace_selection("ж");
    let caret = field.caret();
    assert!(matches!(
        field.replace_selection("а"),
        TextInputResponse::LayoutRejected(TextError::TooManyGlyphs { .. })
    ));
    assert!(matches!(
        field.replace_selection("12345"),
        TextInputResponse::Rejected(TextEditError::TooManyBytes)
    ));
    assert_eq!(field.editor().text(), "ёж");
    assert_eq!(field.caret(), caret);
    modifiers(&mut field, ModifiersState::CONTROL);
    press(&mut field, KeyCode::KeyZ, None);
    assert_eq!(field.editor().text(), "ё");
}

#[test]
fn multiline_resize_keeps_the_selection_and_scrolls_to_the_head() {
    let mut field = input(&"Я".repeat(40), Default::default(), Default::default());
    let narrow = Rect {
        size: Size::new(46, 60),
        ..bounds()
    };
    field.set_bounds(narrow).unwrap();
    assert!(field.scroll[1] > 0.0);
    assert!(field.content().contains(field.ime_area().unwrap().origin));
    assert_eq!(field.editor().selection().head, 80);
    modifiers(&mut field, ModifiersState::CONTROL);
    press(&mut field, KeyCode::Home, None);
    assert_eq!(field.scroll[1], 0.0);
    assert_eq!(field.ime_area().unwrap().origin, field.content().origin);
}
