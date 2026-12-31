use super::*;
use model::Confirm;
use yuyib::platform::winit::event::Ime;

fn caption(b: &mut Board, id: u64) -> String {
    let (tree, _) = panels::view(b, panels::SIZE).build().unwrap();
    tree.root()
        .children()
        .iter()
        .find(|c| c.id().get() == id)
        .unwrap()
        .accessible_label()
        .unwrap()
        .to_owned()
}

#[test]
fn editor_and_preview_retain_long_choice_strings_and_bound_accessible_names() {
    for size in [255, 256, 257, 512] {
        let mut file = board().file().clone();
        let start = board().selected;
        let text = "Я".repeat(size / 2) + if size % 2 == 1 { "!" } else { "" };
        file.nodes[start].choices[0].text.clone_from(&text);
        file.build().unwrap();
        let mut b = Board::new(file, None, None);
        let label = caption(&mut b, 200);
        assert!(label.len() <= 256 && label.starts_with("Ответ 1.") && label.ends_with('…'));
        b.perform(Action::Preview);
        let label = caption(&mut b, 100);
        assert_eq!(b.file().nodes[start].choices[0].text, text);
        if size <= 256 {
            assert_eq!(label, text);
        } else {
            assert!(label.len() <= 256 && label.ends_with('…'));
            assert!(text.starts_with(label.trim_end_matches('…')));
        }
    }
}

#[test]
fn choice_editor_accepts_exactly_one_line_at_the_domain_limit() {
    use yuyib::ui_text::TextEditor;
    for kind in [Field::NewChoice, Field::Caption(0)] {
        let limits = fields::field_limits(kind, "");
        assert_eq!(limits.max_lines, 1);
        assert!(TextEditor::new(&"Я".repeat(256), limits).is_ok());
        assert!(TextEditor::new(&("Я".repeat(256) + "!"), limits).is_err());
        assert!(TextEditor::new("Да\nНет", limits).is_err());
    }
}

#[test]
fn invalid_draft_stays_focused_and_clears_the_error_on_correction() {
    let mut e = app(panels::SIZE);
    act(&mut e, Action::Write(Field::NewChoice));
    button(&mut e, 50);
    let revision = e.state.borrow().b.revision;
    assert!(e.state.borrow().b.warning);
    assert!(
        e.state
            .borrow()
            .active
            .as_ref()
            .unwrap()
            .input
            .editor()
            .is_focused()
    );
    e.event(&WindowEvent::Ime(Ime::Enabled));
    e.event(&WindowEvent::Ime(Ime::Commit("Новый вопрос?".into())));
    tick(&mut e, panels::SIZE);
    let state = e.state.borrow();
    assert!(state.b.revision > revision && !state.b.warning);
    assert!(state.b.message.is_empty());
    assert_eq!(
        state.active.as_ref().unwrap().input.editor().text(),
        "Новый вопрос?"
    );
}

#[test]
fn closing_from_a_draft_uses_an_independent_control_and_safe_initial_focus() {
    let mut e = app(panels::SIZE);
    button(&mut e, 23);
    e.state
        .borrow_mut()
        .active
        .as_mut()
        .unwrap()
        .input
        .replace_selection("В эфире");
    assert!(!e.state.borrow_mut().b.try_close());
    tick(&mut e, panels::SIZE);
    assert_eq!(e.state.borrow().b.confirm, Some(Confirm::Discard));
    assert_eq!(
        e.ui.input_state().unwrap().focused(),
        Some(WidgetId::new(51))
    );
    let layout = e.ui.cached_layout().unwrap();
    assert!(layout.bounds(WidgetId::new(50)).is_none());
    assert!(layout.bounds(WidgetId::new(55)).is_some());
    let p = card(&e, 0);
    drag(&mut e, p, p);
    let state = e.state.borrow();
    assert!(state.b.confirm.is_none() && !state.b.exit);
    assert_eq!(
        state.active.as_ref().unwrap().input.editor().text(),
        "В эфире"
    );
}

#[test]
fn outside_dismisses_search_without_activating_a_control_beneath_it() {
    let mut e = app(panels::SIZE);
    button(&mut e, 11);
    assert_eq!(e.state.borrow().b.field, Some(Field::Search));
    button(&mut e, 14);
    let state = e.state.borrow();
    assert!(state.b.field.is_none() && state.b.play.is_none());
}

#[test]
fn zoom_tip_has_one_deadline_and_clears_when_modal_opens() {
    let mut e = app(Size::new(320, 568));
    let r =
        e.ui.cached_layout()
            .unwrap()
            .bounds(WidgetId::new(41))
            .unwrap();
    pointer(&mut e, center(r));
    tick(&mut e, Size::new(320, 568));
    let now = std::time::Instant::now();
    e.tips.update(&e.ui, false, now + Duration::from_secs(2));
    assert!(e.tips.visible().is_some());
    act(&mut e, Action::Write(Field::Text));
    assert!(e.tips.visible().is_none());
}

#[test]
fn first_composed_character_after_opening_an_editor_does_not_need_a_redraw() {
    for kind in [Field::Text, Field::Search] {
        let mut e = app(panels::SIZE);
        e.state.borrow_mut().dispatch(Action::Write(kind));
        assert!(e.state.borrow().active.is_none());
        e.event(&WindowEvent::Ime(Ime::Enabled));
        e.event(&WindowEvent::Ime(Ime::Commit("Э".into())));
        let state = e.state.borrow();
        assert_eq!(state.active.as_ref().unwrap().input.editor().text(), "Э");
        if kind == Field::Search {
            assert_eq!(state.b.query, "Э");
        }
    }
}

#[test]
fn cancelling_and_reopening_the_same_prompt_resets_focus_even_between_frames() {
    let mut e = app(panels::SIZE);
    button(&mut e, 23);
    assert!(!e.state.borrow_mut().b.try_close());
    tick(&mut e, panels::SIZE);
    assert!(e.ui.focus_control(panels::SIZE, WidgetId::new(55)).unwrap());
    e.state.borrow_mut().dispatch(Action::Cancel);
    assert!(!e.state.borrow_mut().b.try_close());
    tick(&mut e, panels::SIZE);
    assert_eq!(
        e.ui.input_state().unwrap().focused(),
        Some(WidgetId::new(51))
    );
}

#[test]
fn confirmed_exit_ignores_later_commands_and_cannot_apply_a_hidden_draft() {
    let mut e = app(panels::SIZE);
    let initial = e.state.borrow().b.file().clone();
    button(&mut e, 23);
    e.state
        .borrow_mut()
        .active
        .as_mut()
        .unwrap()
        .input
        .replace_selection("Новый черновик");
    assert!(!e.state.borrow_mut().b.try_close());
    tick(&mut e, panels::SIZE);
    button(&mut e, 55);
    let mut state = e.state.borrow_mut();
    assert!(state.b.exit);
    let revision = state.b.revision;
    state.dispatch(Action::Accept);
    state.b.perform(Action::Next(1));
    assert_eq!(state.b.file(), &initial);
    assert_eq!(state.b.revision, revision);
}
