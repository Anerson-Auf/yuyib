use super::*;
use std::num::NonZeroU32;

fn list() -> Node {
    let mut node = Node::new(Role::List);
    node.set_label("Микшер");
    node.set_bounds(Rect::new(0.0, 0.0, 320.0, 100.0));
    node
}

fn check_actions(node: &Node, enabled: bool) {
    assert_eq!(node.is_disabled(), !enabled);
    assert!(!node.supports_action(Action::Click));
    for action in [
        Action::Focus,
        Action::SetValue,
        Action::Increment,
        Action::Decrement,
    ] {
        assert_eq!(node.supports_action(action), enabled);
    }
}

#[test]
fn live_slider_and_list_row_publish_ranges_and_only_changed_values() {
    let make = |value| {
        let mut window = WindowSnapshot::new("Звук").unwrap();
        let root = window
            .push_control(NonZeroU32::MIN, slider(u32::MAX, u32::MAX), false)
            .unwrap();
        let parent = window
            .push_list(2.try_into().unwrap(), list(), 100)
            .unwrap();
        let row = window
            .push_list_row(parent, 42, 3.try_into().unwrap(), slider(11, value), true)
            .unwrap();
        (window, root, row)
    };
    let (before, _, _) = make(0);
    let (after, root, row) = make(11);
    check_actions(after.control(root).unwrap(), true);
    let node = after.control(row).unwrap();
    check_actions(node, true);
    assert_eq!(node.numeric_value(), Some(11.0));
    assert_eq!(node.numeric_value_jump(), Some(2.0));
    let tree = Tree::new(after.tree(), true);
    let focus = tree.state().focus().unwrap();
    assert_eq!(focus.role(), Role::Slider);
    assert_eq!(focus.position_in_set(), Some(42));
    let delta = after.update_from(&before);
    assert_eq!(delta.focus, row);
    assert_eq!(delta.nodes[1..], [(row, node.clone())]);
}

#[test]
fn malformed_slider_does_not_consume_a_registration_focus_or_row() {
    let mut window = WindowSnapshot::new("Звук").unwrap();
    let parent = window.push_list(NonZeroU32::MIN, list(), 1).unwrap();
    let id = NonZeroU32::new(2).unwrap();
    let invalid: &[fn(&mut Node)] = &[
        |n| n.set_toggled(true.into()),
        Node::clear_min_numeric_value,
        Node::clear_max_numeric_value,
        Node::clear_numeric_value,
        Node::clear_numeric_value_step,
        Node::clear_numeric_value_jump,
        |n| n.set_min_numeric_value(-1.0),
        |n| n.set_max_numeric_value(11.5),
        |n| n.set_max_numeric_value(f64::INFINITY),
        |n| {
            n.set_max_numeric_value(f64::from(u32::MAX) + 1.0);
            n.set_numeric_value_jump(f64::from(u32::MAX.div_ceil(10)));
        },
        |n| n.set_numeric_value(f64::NAN),
        |n| n.set_numeric_value(-1.0),
        |n| n.set_numeric_value(1.5),
        |n| n.set_numeric_value(12.0),
        |n| n.set_numeric_value_step(0.5),
        |n| n.set_numeric_value_jump(1.0),
    ];
    for mutate in invalid {
        let mut node = slider(11, 5);
        mutate(&mut node);
        assert_eq!(
            window.push_control(id, node.clone(), true),
            Err(AccessError::WrongTarget)
        );
        assert_eq!(
            window.push_list_row(parent, 0, id, node, true),
            Err(AccessError::WrongTarget)
        );
    }
    assert_eq!(
        window.push_control(id, slider(0, 0), true),
        Err(AccessError::WrongTarget)
    );
    assert!(window.control(parent).unwrap().children().is_empty());
    window
        .push_list_row(parent, 0, id, slider(1, 0), true)
        .unwrap();
}

#[test]
fn disabled_and_composing_sliders_keep_values_without_actions() {
    let mut field = editor("A");
    field.set_preedit("B", Some((0, 1))).unwrap();
    let mut composing = WindowSnapshot::from(snapshot(&field).unwrap());
    let mut window = WindowSnapshot::new("Звук").unwrap();
    let mut disabled = slider(10, 4);
    disabled.set_disabled();
    disabled.add_action(Action::SetValue);
    let mut parent = list();
    parent.set_disabled();
    let parent = window.push_list(NonZeroU32::MIN, parent, 1).unwrap();
    let row = window
        .push_list_row(parent, 0, 2.try_into().unwrap(), slider(10, 4), false)
        .unwrap();
    check_actions(window.control(row).unwrap(), false);
    for (view, node) in [(&mut window, disabled), (&mut composing, slider(10, 4))] {
        let id = NonZeroU32::new(3).unwrap();
        assert_eq!(
            view.push_control(id, node.clone(), true),
            Err(AccessError::WrongTarget)
        );
        let target = view.push_control(id, node, false).unwrap();
        let published = view.control(target).unwrap();
        assert_eq!(published.numeric_value(), Some(4.0));
        check_actions(published, false);
    }
}
