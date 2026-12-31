use super::*;
use yuyib_ui_text::clipboard::MemoryClipboard;

#[test]
fn native_metrics_keep_directional_selection_history_and_clipboard() {
    let mut field = input("ё", Default::default(), Default::default());
    let clipboard = Arc::new(MemoryClipboard::new(64));
    field.set_clipboard(Some(clipboard.clone()));
    field.replace_selection("ж");
    modifiers(&mut field, ModifiersState::SHIFT);
    press(&mut field, KeyCode::ArrowLeft, None);
    let selection = field.editor().selection();
    assert!(selection.head < selection.anchor);
    field.replace_selection("!");
    modifiers(&mut field, ModifiersState::CONTROL);
    press(&mut field, KeyCode::KeyZ, None);
    let before = field.caret().unwrap();

    field.set_metrics_and_bounds(24., 30., bounds()).unwrap();
    assert!(field.editor().is_focused());
    assert_eq!(field.editor().text(), "ёж");
    assert_eq!(field.editor().selection(), selection);
    assert!(field.caret().unwrap().height > before.height);
    field.clipboard_action(ClipboardAction::Copy);
    assert_eq!(clipboard.read(64).unwrap(), "ж".as_bytes());
    press(&mut field, KeyCode::KeyY, None);
    assert_eq!(field.editor().text(), "ё!");
    assert_eq!(field.shaped.metrics().font_size.to_bits(), 24_f32.to_bits());
    press(&mut field, KeyCode::KeyZ, None);
    press(&mut field, KeyCode::KeyZ, None);
    assert_eq!(field.editor().text(), "ё");
}

#[test]
fn native_metrics_keep_preedit_scrolled_into_the_new_bounds() {
    let mut field = input("x", Default::default(), Default::default());
    field.handle_window_event(&WindowEvent::Ime(Ime::Enabled));
    field.handle_window_event(&WindowEvent::Ime(Ime::Preedit("\nя".repeat(8), None)));
    let marked = field.editor().marked_range().unwrap();
    let moved = Rect {
        origin: Point::new(310, 120),
        size: Size::new(180, 90),
    };
    field.set_metrics_and_bounds(24., 30., moved).unwrap();
    assert_eq!(field.editor().text(), "x");
    assert_eq!(field.editor().marked_range(), Some(marked));
    assert!(field.caret().is_none());
    assert!(field.scroll[1] > 0.);
    assert!(moved.contains(field.ime_area().unwrap().origin));
    field.handle_window_event(&WindowEvent::Ime(Ime::Commit("я".into())));
    assert_eq!(field.editor().text(), "xя");
    assert!(field.caret().is_some());
    field.set_focused(false);
    field.set_metrics_and_bounds(16., 20., bounds()).unwrap();
    assert!(!field.editor().is_focused());
}

#[test]
fn native_metrics_reject_invalid_or_unrecoverable_layout_atomically() {
    let mut field = input(
        "ЖЖЖЖ",
        Default::default(),
        TextLimits {
            max_lines: 1,
            ..Default::default()
        },
    );
    modifiers(&mut field, ModifiersState::CONTROL);
    press(&mut field, KeyCode::KeyA, None);
    modifiers(&mut field, ModifiersState::empty());
    field.replace_selection("i");
    field.handle_window_event(&WindowEvent::Ime(Ime::Enabled));
    field.handle_window_event(&WindowEvent::Ime(Ime::Preedit("i".into(), Some((1, 1)))));
    let before = field.shaped.clone();
    let caret = field.caret().unwrap();
    field.glyphs = Some((field.origin(), TextDrawList::default()));
    let narrow = Rect {
        size: Size::new(60, 72),
        ..bounds()
    };
    assert!(matches!(
        field.set_metrics_and_bounds(f32::NAN, 30., narrow),
        Err(TextError::InvalidMetric("font_size"))
    ));
    // Both "i" and "ii" fit, but Escape must still be able to restore "ЖЖЖЖ".
    assert!(matches!(
        field.set_metrics_and_bounds(24., 30., narrow),
        Err(TextError::TooManyLines { .. })
    ));
    assert_eq!(field.bounds, bounds());
    assert_eq!(field.shaped, before);
    assert_eq!(field.editor().display_text(), "ii");
    assert_eq!(field.caret(), Some(caret));
    field.set_metrics_and_bounds(16., 20., bounds()).unwrap();
    assert!(field.glyphs.is_some());
    field.set_metrics_and_bounds(16., 24., bounds()).unwrap();
    assert!(field.glyphs.is_none());
    press(&mut field, KeyCode::Escape, None);
    press(&mut field, KeyCode::Escape, None);
    assert_eq!(field.editor().text(), "ЖЖЖЖ");
}
