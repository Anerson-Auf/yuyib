use super::super::tests::measured;
use super::*;
use crate::{TextEditLimits, TextMovement};
use accesskit_consumer::Tree;

mod sliders;

pub(super) fn editor(text: &str) -> TextEditor {
    let mut field = TextEditor::new(text, TextEditLimits::default()).unwrap();
    field.set_focused(true);
    field
}

pub(super) fn snapshot(field: &TextEditor) -> Result<TextSnapshot, AccessError> {
    let row: Vec<_> = field
        .display_stops()
        .windows(2)
        .map(|w| (w[0]..w[1], 10.0, false))
        .collect();
    let shaped = measured(&[&row]);
    let layout = field.layout_at(&shaped, 0.0, 0.0).unwrap();
    field.access_snapshot("Имя", layout, Rect::new(0.0, 0.0, 300.0, 30.0), 1.0)
}

pub(super) fn request(action: Action, data: Option<ActionData>) -> ActionRequest {
    ActionRequest {
        action,
        data,
        target_tree: TreeId::ROOT,
        target_node: FIELD,
    }
}

pub(super) fn button() -> Node {
    let mut button = Node::new(Role::Button);
    button.set_label("Применить");
    button.set_bounds(Rect::new(1.0, 3.0, 201.0, 31.0));
    button
}

pub(super) fn slider(steps: u32, value: u32) -> Node {
    let mut node = Node::new(Role::Slider);
    node.set_label("Громкость");
    node.set_bounds(Rect::new(1.0, 3.0, 201.0, 31.0));
    node.set_min_numeric_value(0.0);
    node.set_max_numeric_value(f64::from(steps));
    node.set_numeric_value(f64::from(value));
    node.set_numeric_value_step(1.0);
    node.set_numeric_value_jump(f64::from(steps.div_ceil(10)));
    node.add_action(Action::Click); // The snapshot must replace builder actions.
    node
}

#[test]
fn live_status_updates_only_the_message_without_moving_focus_or_accepting_actions() {
    use accesskit::Live;
    use std::num::NonZeroU32;
    let make = |name: &str| {
        let mut line = Node::new(Role::Status);
        line.set_label(name);
        line.set_bounds(Rect::new(0., 0., 384., 22.));
        line.add_action(Action::Click);
        line.add_action(Action::SetValue);
        line.add_action(Action::Focus);
        let mut window = WindowSnapshot::new("Остров").unwrap();
        let id = window.push_status(NonZeroU32::MIN, line).unwrap();
        let focus = window
            .push_control(2.try_into().unwrap(), button(), true)
            .unwrap();
        (window, id, focus)
    };
    let (before, id, focus) = make("Зажгите три маяка");
    let (after, current, _) = make("Горит один маяк");
    assert_eq!(current, id);
    let node = after.control(id).unwrap();
    assert_eq!(node.live(), Some(Live::Polite));
    for action in [Action::Click, Action::Focus, Action::SetValue] {
        assert!(!node.supports_action(action));
    }
    let changed = after.update_from(&before);
    assert_eq!(changed.focus, focus);
    assert_eq!(changed.nodes.len(), 2);
    assert_eq!(changed.nodes[1], (id, node.clone()));
    assert_eq!(after.update_from(&after).nodes.len(), 1);
    let tree = Tree::new(after.tree(), true);
    assert_eq!(tree.state().focus().unwrap().role(), Role::Button);
}

#[test]
fn status_registration_is_exclusive_and_validated_before_publication() {
    use accesskit::Live;
    use std::num::NonZeroU32;
    let mut window = WindowSnapshot::new("Остров").unwrap();
    let key = NonZeroU32::MIN;
    assert_eq!(
        window.push_status(key, button()),
        Err(AccessError::WrongTarget)
    );
    let mut line = Node::new(Role::Status);
    assert_eq!(
        window.push_status(key, line.clone()),
        Err(AccessError::InvalidLabel)
    );
    line.set_label("Путь изменён");
    assert_eq!(
        window.push_status(key, line.clone()),
        Err(AccessError::InvalidGeometry)
    );
    line.set_bounds(Rect::new(4., 1., 192., 19.));
    line.set_live(Live::Off);
    assert_eq!(
        window.push_control(key, line.clone(), true),
        Err(AccessError::WrongTarget)
    );
    let id = window.push_status(key, line).unwrap();
    assert_eq!(window.control(id).unwrap().live(), Some(Live::Off));
    assert_eq!(
        window.push_control(key, button(), false),
        Err(AccessError::WrongTarget)
    );
    assert_eq!(window.tree().focus, ROOT);
}

#[test]
fn window_exposes_the_real_order_and_size_of_a_virtual_list() {
    use std::num::NonZeroU32;
    let mut list = Node::new(Role::List);
    list.set_label("Палитра");
    list.set_bounds(Rect::new(0., 0., 480., 72.));
    list.add_action(Action::Focus);
    let mut view = WindowSnapshot::new("Слои").unwrap();
    assert_eq!(
        view.push_list(NonZeroU32::MIN, list.clone(), usize::MAX),
        Err(AccessError::WrongTarget)
    );
    let parent = view.push_list(NonZeroU32::MIN, list, 100_000).unwrap();
    assert!(!view.control(parent).unwrap().supports_action(Action::Focus));
    let first = view
        .push_list_row(parent, 99_997, 2.try_into().unwrap(), button(), false)
        .unwrap();
    for (target, index) in [
        (first, 1),
        (parent, 99_997),
        (parent, 10),
        (parent, 100_000),
    ] {
        assert_eq!(
            view.push_list_row(target, index, 3.try_into().unwrap(), button(), true),
            Err(AccessError::WrongTarget)
        );
    }
    let last = view
        .push_list_row(parent, 99_999, 3.try_into().unwrap(), button(), true)
        .unwrap();
    assert_eq!(view.control(parent).unwrap().children(), &[first, last]);
    let tree = Tree::new(view.tree(), true);
    let focus = tree.state().focus().unwrap();
    assert_eq!(focus.role(), Role::Button);
    assert_eq!(focus.position_in_set(), Some(99_999));
    assert_eq!(
        focus.size_of_set_from_container(&|_| accesskit_consumer::FilterResult::Include),
        Some(100_000)
    );
    assert!(view.control(last).unwrap().supports_action(Action::Click));
}

#[test]
fn window_combines_editors_and_controls_without_aliasing_targets_or_focus() {
    use std::num::NonZeroU32;
    let one = NonZeroU32::MIN;
    let mut field = editor("🚀");
    let mut window = WindowSnapshot::from(snapshot(&field).unwrap());
    assert!(window.has_text_focus());
    assert_eq!(
        window.push_control(one, button(), true),
        Err(AccessError::WrongTarget)
    );
    let id = window.push_control(one, button(), false).unwrap();
    assert!(window.field(id).is_none());
    assert!(window.control(FIELD).is_none());
    let tree = Tree::new(window.tree(), true);
    assert_eq!(tree.state().focus().unwrap().document_range().text(), "🚀");
    assert!(window.control(id).unwrap().supports_action(Action::Click));
    field.set_preedit("東京", Some((0, 6))).unwrap();
    let mut preview = WindowSnapshot::new("Слои").unwrap();
    preview
        .push(named(&field, 1, "note", true).unwrap())
        .unwrap();
    assert_eq!(preview.push_control(one, button(), false), Ok(id));
    assert!(preview.is_composing());
    let node = preview.control(id).unwrap();
    assert!(
        node.is_disabled()
            && !node.supports_action(Action::Click)
            && !node.supports_action(Action::Focus)
    );
    let tree = Tree::new(preview.tree(), true);
    assert_eq!(tree.state().focus().unwrap().author_id(), Some("note"));
    let mut control = WindowSnapshot::new("Слои").unwrap();
    assert_eq!(control.push_control(one, button(), true), Ok(id));
    assert!(!control.has_text_focus());
    assert_eq!(
        Tree::new(control.tree(), true)
            .state()
            .focus()
            .unwrap()
            .role(),
        Role::Button
    );
    assert_eq!(control.update_from(&window).nodes.len(), 1);
    assert_eq!(control.update_from(&preview).nodes.len(), 2);
}

#[test]
fn control_registrations_validate_geometry_roles_budget_and_actions() {
    use std::num::NonZeroU32;
    let mut window = WindowSnapshot::new("Слои").unwrap();
    let one = NonZeroU32::MIN;
    let mut invalid = button();
    invalid.set_bounds(Rect::new(4.0, 0.0, f64::NAN, 1.0));
    assert_eq!(
        window.push_control(one, invalid, false),
        Err(AccessError::InvalidGeometry)
    );
    let mut invalid = button();
    invalid.set_label("x\0y");
    assert_eq!(
        window.push_control(one, invalid, false),
        Err(AccessError::InvalidLabel)
    );
    for role in [Role::CheckBox, Role::Switch, Role::TextInput] {
        assert_eq!(
            window.push_control(one, Node::new(role), false),
            Err(AccessError::WrongTarget)
        );
    }
    let mut parent = button();
    parent.set_hidden();
    assert_eq!(
        window.push_control(one, parent.clone(), false),
        Err(AccessError::WrongTarget)
    );
    parent.clear_hidden();
    parent.push_child(ROOT);
    assert_eq!(
        window.push_control(one, parent, false),
        Err(AccessError::WrongTarget)
    );
    assert_eq!(
        window.push_control(NonZeroU32::MAX, button(), false),
        Err(AccessError::WrongTarget)
    );
    let mut disabled = button();
    disabled.add_action(Action::SetValue);
    disabled.set_disabled();
    assert_eq!(
        window.push_control(one, disabled.clone(), true),
        Err(AccessError::WrongTarget)
    );
    let id = window.push_control(one, disabled, false).unwrap();
    assert!(
        !window
            .control(id)
            .unwrap()
            .supports_action(Action::SetValue)
    );
    assert_eq!(
        window.push_control(one, button(), false),
        Err(AccessError::WrongTarget)
    );
    for n in 2..=MAX_WINDOW_CONTROLS as u32 {
        window
            .push_control(n.try_into().unwrap(), button(), false)
            .unwrap();
    }
    assert_eq!(
        window.push_control((i32::MAX as u32).try_into().unwrap(), button(), false),
        Err(AccessError::WrongTarget)
    );
    assert_eq!(window.tree().nodes.len(), 1 + MAX_WINDOW_CONTROLS);
}

pub(super) fn named(
    field: &TextEditor,
    instance: u32,
    key: &str,
    enabled: bool,
) -> Result<Arc<TextSnapshot>, AccessError> {
    let row: Vec<_> = field
        .display_stops()
        .windows(2)
        .map(|w| (w[0]..w[1], 10.0, false))
        .collect();
    let shaped = measured(&[&row]);
    field
        .access_field(
            FieldIdentity {
                instance: instance.try_into().unwrap(),
                key,
                enabled,
            },
            "Слой",
            field.layout_at(&shaped, 4.0, 3.0).unwrap(),
            Rect::new(0.0, 0.0, 300.0, 30.0),
            1.5,
        )
        .map(Arc::new)
}

#[test]
fn window_rejects_duplicate_instances_keys_and_focus_and_foreign_positions() {
    let mut active = editor("🚀е\u{301}");
    let mut other = editor("тень");
    let mut view = WindowSnapshot::new("Слои").unwrap();
    let a = named(&active, 1, "layer.name", true).unwrap();
    view.push(a.clone()).unwrap();
    assert!(matches!(
        named(&active, 4, "locked", false),
        Err(AccessError::WrongTarget)
    ));
    assert_eq!(
        view.push(named(&other, 2, "layer.note", true).unwrap()),
        Err(AccessError::WrongTarget)
    );
    other.set_focused(false);
    for (instance, key) in [(1, "layer.note"), (2, "layer.name")] {
        assert_eq!(
            view.push(named(&other, instance, key, true).unwrap()),
            Err(AccessError::WrongTarget)
        );
    }
    let b = named(&other, u32::MAX, "layer.note", false).unwrap();
    view.push(b.clone()).unwrap();
    let tree = Tree::new(view.tree(), true);
    let focus = tree.state().focus().unwrap();
    assert_eq!(focus.author_id(), Some("layer.name"));
    assert_eq!(focus.document_range().text(), active.text());
    assert_eq!(a.caret().unwrap().x0, 36.0);
    let mut select = b.select_utf16(0, 1, TextAffinity::Before).unwrap();
    assert_eq!(a.apply(&mut active, &select), Err(AccessError::WrongTarget));
    select.target_node = a.field_node();
    assert_eq!(
        a.apply(&mut active, &select),
        Err(AccessError::InvalidPosition)
    );
    assert_eq!(active.selection().range(), 8..8);
    let mut focus = request(Action::Focus, None);
    focus.target_node = b.field_node();
    assert_eq!(
        b.apply(&mut other, &focus),
        Err(AccessError::Edit(TextEditError::Unfocused))
    );
    assert!(!other.is_focused());
}

#[test]
fn window_delta_keeps_unchanged_siblings_and_removes_all_old_ranges() {
    use accesskit_consumer::{NodeRef, TreeChangeHandler};
    #[derive(Default)]
    struct Removed(usize);
    impl TreeChangeHandler for Removed {
        fn node_added(&mut self, _: &NodeRef) {}
        fn node_updated(&mut self, _: &NodeRef, _: &NodeRef) {}
        fn focus_moved(&mut self, _: Option<&NodeRef>, _: Option<&NodeRef>) {}
        fn node_removed(&mut self, _: &NodeRef) {
            self.0 += 1;
        }
    }
    let mut old = WindowSnapshot::new("Слои").unwrap();
    let a = named(&editor(&"я".repeat(300)), 3, "name", true).unwrap();
    let mut note = editor("日本語");
    note.set_focused(false);
    let b = named(&note, 2, "note", true).unwrap();
    old.push(a.clone()).unwrap();
    old.push(b.clone()).unwrap();
    let mut tree = Tree::new(old.tree(), true);
    let mut next = WindowSnapshot::new("Слои").unwrap();
    next.push(b.clone()).unwrap();
    let delta = next.update_from(&old);
    assert_eq!(delta.nodes.len(), 1);
    let mut removed = Removed::default();
    tree.update_and_process_changes(delta, &mut removed);
    assert_eq!(removed.0, a.tree().nodes.len() - 1);
    assert_eq!(tree.state().focus().unwrap().role(), Role::Window);
    let mut last = WindowSnapshot::new("Слои").unwrap();
    let replacement = named(&editor(""), 4, "name", true).unwrap();
    last.push(b).unwrap();
    last.push(replacement.clone()).unwrap();
    tree.update_and_process_changes(last.update_from(&next), &mut removed);
    let focus = tree.state().focus().unwrap();
    assert_eq!(focus.author_id(), Some("name"));
    assert_eq!(focus.document_range().text(), "");
    assert!(last.field(a.field_node()).is_none());
    assert!(last.field(replacement.field_node()).is_some());
}

#[test]
fn utf16_positions_respect_graphemes_surrogates_and_backward_selection() {
    let mut field = editor("🚀е\u{301}漢");
    let view = snapshot(&field).unwrap();
    assert_eq!(view.selection_utf16(), Some((5, 5)));
    for index in [1, 3, 6, usize::MAX] {
        assert_eq!(
            view.select_utf16(0, index, TextAffinity::Before),
            Err(AccessError::InvalidPosition)
        );
    }
    let select = view.select_utf16(5, 2, TextAffinity::After).unwrap();
    view.apply(&mut field, &select).unwrap();
    assert_eq!(field.selection().anchor, 11);
    assert_eq!(field.selection().head, 4);
    let selected = snapshot(&field).unwrap();
    let tree = Tree::new(selected.tree().clone(), true);
    let input = tree.state().focus().unwrap();
    assert_eq!(input.role(), Role::MultilineTextInput);
    assert_eq!(input.document_range().text(), field.text());
    assert_eq!(input.text_selection().unwrap().text(), "е\u{301}漢");
    assert_eq!(selected.selection_utf16(), Some((5, 2)));
    let replace = request(
        Action::ReplaceSelectedText,
        Some(ActionData::Value("文".into())),
    );
    assert_eq!(
        view.apply(&mut field, &replace),
        Err(AccessError::StaleSnapshot)
    );
    selected.apply(&mut field, &replace).unwrap();
    assert_eq!(field.text(), "🚀文");
    assert!(field.undo());
    assert_eq!(field.selection().range(), 4..11);
}

#[test]
fn rtl_runs_keep_document_order_and_clipped_physical_geometry() {
    let mut field = editor("aאבb");
    let text = measured(&[&[
        (0..1, 10.0, false),
        (3..5, 10.0, true),
        (1..3, 10.0, true),
        (5..6, 10.0, false),
    ]]);
    field
        .select(TextSelection {
            anchor: 0,
            head: 3,
            affinity: TextAffinity::Before,
        })
        .unwrap();
    let layout = field.layout_at(&text, 5.0, -2.0).unwrap();
    let clip = Rect::new(8.0, 1.0, 33.0, 18.0);
    let view = field.access_snapshot("Имя", layout, clip, 1.5).unwrap();
    assert_eq!(view.caret(), Some(Rect::new(37.5, 1.5, 40.5, 27.0)));
    assert_eq!(
        view.selection_rects(),
        &[
            Rect::new(12.0, 1.5, 22.5, 27.0),
            Rect::new(37.5, 1.5, 49.5, 27.0)
        ]
    );
    let tree = Tree::new(view.tree().clone(), true);
    let input = tree.state().focus().unwrap();
    assert_eq!(input.document_range().text(), "aאבb");
    let selection = input.text_selection().unwrap();
    assert_eq!(selection.text(), "aא");
    assert_eq!(selection.bounding_boxes(), view.selection_rects());
    let hidden = field
        .access_snapshot("Имя", layout, Rect::ZERO, 2.0)
        .unwrap();
    assert!(hidden.selection_rects().is_empty());
    assert!(hidden.caret().is_none());
}

#[test]
fn wrapped_character_edges_and_empty_values_survive_tree_updates() {
    let mut field = editor("字文");
    let text = measured(&[&[(0..3, 12.0, false)], &[(3..6, 12.0, false)]]);
    for (side, y) in [(TextAffinity::Before, 0.0), (TextAffinity::After, 20.0)] {
        field.select(TextSelection::caret(3, side)).unwrap();
        let layout = field.layout_at(&text, 0.0, 0.0).unwrap();
        let view = field
            .access_snapshot("Имя", layout, Rect::new(0.0, 0.0, 50.0, 50.0), 1.0)
            .unwrap();
        assert_eq!(view.caret().unwrap().y0, y);
        let tree = Tree::new(view.tree().clone(), true);
        let input = tree.state().focus().unwrap();
        let range = input.text_selection().unwrap();
        assert_eq!(range.bounding_boxes()[0].y0, y);
        let select = view.select_utf16(1, 1, side).unwrap();
        view.apply(&mut field, &select).unwrap();
        assert_eq!(field.selection().affinity, side);
    }
    let value = request(Action::SetValue, Some(ActionData::Value("".into())));
    snapshot(&field).unwrap().apply(&mut field, &value).unwrap();
    let empty = snapshot(&field).unwrap();
    let tree = Tree::new(empty.tree().clone(), true);
    let input = tree.state().focus().unwrap();
    assert!(input.supports_text_ranges());
    assert_eq!(input.document_range().text(), "");
    assert_eq!(empty.selection_utf16(), Some((0, 0)));
    assert!(empty.caret().is_some());
    assert!(field.undo());
    assert_eq!(
        field.selection(),
        TextSelection::caret(3, TextAffinity::After)
    );
}

#[test]
fn composition_bounds_selection_focus_and_cancellation() {
    let mut field = editor("🙂");
    field.set_preedit("е\u{301}字", Some((4, 2))).unwrap();
    assert_eq!(
        field.set_preedit("", Some((0, 1))),
        Err(TextEditError::InvalidPreeditCursor)
    );
    let view = snapshot(&field).unwrap();
    assert_eq!(view.selection_utf16(), Some((4, 2)));
    assert_eq!(view.composition_utf16(), Some(2..5));
    assert_eq!(view.text(), "🙂е\u{301}字");
    assert_eq!(field.text(), "🙂");
    let replace = request(Action::SetValue, Some(ActionData::Value("文".into())));
    assert_eq!(
        view.apply(&mut field, &replace),
        Err(AccessError::Composing)
    );
    field.set_preedit("字", None).unwrap();
    let hidden = snapshot(&field).unwrap();
    assert_eq!(hidden.selection_utf16(), None);
    assert!(hidden.caret().is_none());
    hidden
        .apply(&mut field, &request(Action::Blur, None))
        .unwrap();
    let blurred = snapshot(&field).unwrap();
    assert_eq!(blurred.tree().focus, ROOT);
    assert_eq!(blurred.text(), "🙂");
    assert_eq!(
        blurred.apply(&mut field, &replace),
        Err(AccessError::Edit(TextEditError::Unfocused))
    );
    blurred
        .apply(&mut field, &request(Action::Focus, None))
        .unwrap();
    snapshot(&field)
        .unwrap()
        .apply(&mut field, &replace)
        .unwrap();
    field.cancel_edit();
    assert_eq!(field.text(), "🙂");
}

#[test]
fn malformed_requests_and_unrepresentable_geometry_fail_atomically() {
    let mut field = editor("ёж");
    let view = snapshot(&field).unwrap();
    let original = field.selection();
    let mut bad = request(Action::SetValue, None);
    assert_eq!(
        view.apply(&mut field, &bad),
        Err(AccessError::UnsupportedAction)
    );
    bad.target_node = ROOT;
    assert_eq!(view.apply(&mut field, &bad), Err(AccessError::WrongTarget));
    for (id, index) in [
        (FIELD, 0),
        (NodeId(u64::MAX), 0),
        (NodeId(FIRST_RUN), usize::MAX),
    ] {
        let p = TextPosition {
            node: id,
            character_index: index,
        };
        let data = ActionData::SetTextSelection(accesskit::TextSelection {
            anchor: p,
            focus: p,
        });
        let bad = request(Action::SetTextSelection, Some(data));
        assert_eq!(
            view.apply(&mut field, &bad),
            Err(AccessError::InvalidPosition)
        );
    }
    for text in ["\0".to_string(), "a".repeat(view.max_bytes() + 1)] {
        let bad = request(Action::SetValue, Some(ActionData::Value(text.into())));
        assert!(matches!(
            view.apply(&mut field, &bad),
            Err(AccessError::Edit(_))
        ));
    }
    assert_eq!(field.text(), "ёж");
    assert_eq!(field.selection(), original);
    assert!(!field.undo());
    let text = measured(&[&[(0..2, 10.0, false), (2..4, 10.0, false)]]);
    let layout = field.layout_at(&text, 0.0, 0.0).unwrap();
    let clip = Rect::new(0.0, 0.0, 30.0, 20.0);
    for scale in [f64::NAN, f64::INFINITY, 0.0, -1.0, f64::MAX] {
        assert!(matches!(
            field.access_snapshot("Имя", layout, clip, scale),
            Err(AccessError::InvalidGeometry)
        ));
    }
    assert!(field.access_snapshot(" ", layout, clip, 1.0).is_err());
    assert!(
        field
            .access_snapshot("Имя", text.layout_at(0.0, 0.0).unwrap(), clip, 1.0)
            .is_err()
    );
    let other = editor("ёж");
    assert!(other.access_snapshot("Имя", layout, clip, 1.0).is_err());
    let short = measured(&[&[(0..2, 10.0, false)]]);
    let stale = field.layout_at(&short, 0.0, 0.0).unwrap();
    assert!(matches!(
        field.access_snapshot("Имя", stale, clip, 1.0),
        Err(AccessError::InvalidLayout)
    ));
    let long = editor(&format!("x{}", "\u{301}".repeat(128)));
    assert!(matches!(snapshot(&long), Err(AccessError::GraphemeTooLong)));
}

#[test]
fn queued_value_cannot_cross_focus_or_composition_sessions() {
    let mut field = editor("old");
    let set = request(Action::SetValue, Some(ActionData::Value("value".into())));
    let old = snapshot(&field).unwrap();
    field.set_focused(false);
    field.set_focused(true);
    assert_eq!(old.apply(&mut field, &set), Err(AccessError::StaleSnapshot));
    let old = snapshot(&field).unwrap();
    field.set_preedit("字", None).unwrap();
    field.cancel_preedit();
    assert_eq!(old.apply(&mut field, &set), Err(AccessError::StaleSnapshot));
    assert_eq!(field.text(), "old");
}

#[test]
fn unrepresentable_replacement_never_breaks_the_next_snapshot() {
    let mut field = editor("ё");
    let view = snapshot(&field).unwrap();
    let marks = "\u{301}".repeat(127);
    let insert = request(
        Action::ReplaceSelectedText,
        Some(ActionData::Value(marks.into())),
    );
    assert_eq!(
        view.apply(&mut field, &insert),
        Err(AccessError::GraphemeTooLong)
    );
    assert_eq!(snapshot(&field).unwrap().text(), "ё");
    assert!(!field.undo());
}

#[test]
fn keyboard_and_accessible_words_do_not_split_prepend_characters() {
    let mut field = editor("\u{600}a b");
    let view = snapshot(&field).unwrap();
    assert!(view.tree().nodes[2].1.word_starts().contains(&2));
    let shaped = measured(&[&[(0..field.text().len(), 30.0, false)]]);
    field
        .move_cursor(TextMovement::StartOfText, false, &shaped)
        .unwrap();
    field
        .move_cursor(TextMovement::NextWord, false, &shaped)
        .unwrap();
    assert_eq!(field.selection().head, "\u{600}a ".len());
    field
        .move_cursor(TextMovement::PreviousWord, false, &shaped)
        .unwrap();
    assert_eq!(field.selection().head, 0);
}

#[test]
fn long_lines_keep_character_and_word_indices_representable() {
    let mut field = editor(&"ёж ".repeat(200));
    let view = snapshot(&field).unwrap();
    assert_eq!(view.runs.len(), 3);
    let tree = Tree::new(view.tree().clone(), true);
    let input = tree.state().focus().unwrap();
    assert_eq!(input.document_range().text(), field.text());
    let shift = view.select_utf16(251, 531, TextAffinity::Before).unwrap();
    view.apply(&mut field, &shift).unwrap();
    assert_eq!(
        snapshot(&field).unwrap().selection_utf16(),
        Some((251, 531))
    );
    let shaped = measured(&[&[(0..field.text().len(), 320.0, false)]]);
    field
        .move_cursor(TextMovement::NextWord, false, &shaped)
        .unwrap();
    assert_eq!(
        snapshot(&field).unwrap().selection_utf16(),
        Some((534, 534))
    );
}

#[cfg(windows)]
#[test]
fn shaped_ranges_round_trip_across_blank_lines_and_mixed_scripts() {
    use crate::{FontSource, TextEngine, TextLayoutOptions, TextLimits, TextWrap};
    let path =
        std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap()).join("Fonts/segoeui.ttf");
    let mut engine =
        TextEngine::from_source(FontSource::file(path), TextLimits::default()).unwrap();
    let options = TextLayoutOptions {
        max_width: Some(34.0),
        wrap: TextWrap::Glyph,
        ..Default::default()
    };
    for text in [
        "",
        "\n",
        "а\n\n漢\n",
        "אב\nג",
        "x字אבb",
        "🚀е\u{301}👩‍💻",
        "عَرَبِيّ",
    ] {
        let mut field = editor(text);
        let shaped = engine.shape(text, options).unwrap();
        let stops = field.display_stops().clone();
        for &end in stops.iter() {
            field
                .select(TextSelection {
                    anchor: 0,
                    head: end,
                    affinity: TextAffinity::Before,
                })
                .unwrap();
            let view = field
                .access_snapshot(
                    "Имя",
                    field.layout_at(&shaped, 3.0, 5.0).unwrap(),
                    Rect::new(0.0, 0.0, 100.0, 240.0),
                    1.25,
                )
                .unwrap();
            let tree = Tree::new(view.tree().clone(), true);
            let input = tree.state().focus().unwrap();
            assert_eq!(input.document_range().text(), text);
            assert_eq!(input.text_selection().unwrap().text(), &text[..end]);
            assert_eq!(
                view.selection_utf16(),
                Some((0, text[..end].encode_utf16().count()))
            );
            assert!(view.caret().is_some(), "{text:?} at {end}");
        }
    }
}
