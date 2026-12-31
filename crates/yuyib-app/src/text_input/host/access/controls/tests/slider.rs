use super::*;
use std::cell::RefCell;
use yuyib_ui::{UiBehaviorRegistry, components::Slider};

fn setup(enabled: bool, bound: bool) -> (ApplicationUi, Rc<RefCell<Vec<u32>>>) {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let mut slider = Slider::new(CHECK, 96).unwrap();
    slider.set_value(48);
    slider.set_enabled(enabled);
    let slider = Rc::new(RefCell::new(slider));
    let mut behaviors = UiBehaviorRegistry::default();
    if bound {
        let target = slider.clone();
        let log = calls.clone();
        behaviors.on_slider_value(CHECK, move |value| {
            assert!(target.borrow_mut().set_value(value));
            log.borrow_mut().push(value);
        });
    }
    let ui = ApplicationUi::from_components(adapter(), VIEWPORT.size, move |_, _, _| {
        let slider = slider.borrow();
        Ok(column(WidgetId::new(0))
            .child(button(BUTTON, "Слой", ()).with_constraints(row()))
            .child(
                slider
                    .widget()
                    .with_constraints(row())
                    .with_accessible_label(format!("Время, {}", slider.value())),
            ))
    })
    .unwrap()
    .with_behaviors(behaviors);
    (ui, calls)
}

fn set(bridge: &Controls, value: f64) -> ActionRequest {
    let mut edit = request(bridge, CHECK, Action::SetValue);
    edit.data = Some(ActionData::NumericValue(value));
    edit
}

#[test]
fn range_edits_refresh_the_published_model_without_moving_focus() {
    let (mut ui, log) = setup(true, true);
    let mut bridge = Controls::default();
    snapshot(&mut bridge, &mut ui, VIEWPORT);
    let focus = request(&bridge, BUTTON, Action::Focus);
    bridge
        .dispatch(&mut ui, VIEWPORT.size, &focus, false, true)
        .unwrap();
    let first = snapshot(&mut bridge, &mut ui, VIEWPORT);
    let edit = set(&bridge, 84.0);
    let node = first.control(edit.target_node).unwrap();
    assert_eq!(node.role(), Role::Slider);
    assert_eq!(node.numeric_value(), Some(48.0));
    assert_eq!(
        (node.min_numeric_value(), node.max_numeric_value()),
        (Some(0.0), Some(96.0))
    );
    assert_eq!(
        (node.numeric_value_step(), node.numeric_value_jump()),
        (Some(1.0), Some(10.0))
    );
    assert!(!node.supports_action(Action::Click));
    for action in [
        Action::SetValue,
        Action::Increment,
        Action::Decrement,
        Action::Focus,
    ] {
        assert!(node.supports_action(action));
    }
    // A hidden probe may edit a range, never take keyboard focus.
    bridge
        .dispatch(&mut ui, VIEWPORT.size, &edit, true, false)
        .unwrap();
    assert!(matches!(
        bridge.dispatch(&mut ui, VIEWPORT.size, &edit, true, false),
        Err(ApplicationUiError::TextAccess(WindowsTextError::Action(
            AccessError::StaleSnapshot
        )))
    ));
    let next = snapshot(&mut bridge, &mut ui, VIEWPORT);
    assert_eq!(next.tree().focus, focus.target_node);
    let node = next.control(edit.target_node).unwrap();
    assert_eq!(node.numeric_value(), Some(84.0));
    assert_eq!(node.label(), Some("Время, 84"));
    let inc = request(&bridge, CHECK, Action::Increment);
    let dec = request(&bridge, CHECK, Action::Decrement);
    for action in [
        edit,
        inc.clone(),
        set(&bridge, 96.),
        inc,
        set(&bridge, 0.),
        dec,
    ] {
        bridge
            .dispatch(&mut ui, VIEWPORT.size, &action, false, true)
            .unwrap();
        assert_eq!(
            snapshot(&mut bridge, &mut ui, VIEWPORT).tree().focus,
            focus.target_node
        );
    }
    assert_eq!(*log.borrow(), [84, 85, 96, 0]);
    let focus = request(&bridge, CHECK, Action::Focus);
    assert!(
        bridge
            .dispatch(&mut ui, VIEWPORT.size, &focus, true, false)
            .is_err()
    );
    bridge
        .dispatch(&mut ui, VIEWPORT.size, &focus, false, true)
        .unwrap();
    assert_eq!(
        snapshot(&mut bridge, &mut ui, VIEWPORT).tree().focus,
        focus.target_node
    );
}

#[test]
fn invalid_slider_edits_never_turn_into_clicks_or_interrupt_a_drag() {
    let (mut ui, log) = setup(true, true);
    let mut bridge = Controls::default();
    snapshot(&mut bridge, &mut ui, VIEWPORT);
    let mut wrong = set(&bridge, 12.);
    wrong.target_node = bridge.visible[&BUTTON].node;
    let mut increment = set(&bridge, 12.);
    increment.action = Action::Increment;
    let mut text = set(&bridge, 12.);
    text.data = Some(ActionData::Value("12".into()));
    for invalid in [
        wrong,
        increment,
        text,
        request(&bridge, CHECK, Action::Click),
        request(&bridge, CHECK, Action::SetValue),
        set(&bridge, -1.0),
        set(&bridge, 42.5),
        set(&bridge, 97.0),
        set(&bridge, f64::NAN),
        set(&bridge, f64::INFINITY),
    ] {
        assert!(matches!(
            bridge.dispatch(&mut ui, VIEWPORT.size, &invalid, false, true),
            Err(ApplicationUiError::TextAccess(WindowsTextError::Action(
                AccessError::UnsupportedAction
            )))
        ));
    }
    let edit = set(&bridge, 22.);
    for (hidden, active) in [(true, true), (false, false)] {
        assert!(
            bridge
                .dispatch(&mut ui, VIEWPORT.size, &edit, hidden, active)
                .is_err()
        );
    }
    assert!(ui.handle_window_event(&WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(70., 30.),
    }));
    flush_primary(&mut ui, ElementState::Pressed);
    snapshot(&mut bridge, &mut ui, VIEWPORT);
    assert_eq!(ui.input_state().unwrap().pressed(), Some(CHECK));
    assert!(matches!(
        bridge.dispatch(&mut ui, VIEWPORT.size, &edit, false, true),
        Err(ApplicationUiError::TextAccess(WindowsTextError::Control(
            UiAccessError::InputPending
        )))
    ));
    assert_eq!(ui.input_state().unwrap().pressed(), Some(CHECK));
    assert!(log.borrow().is_empty());
}

#[test]
fn disabled_and_unbound_sliders_are_readable_but_never_actionable() {
    for (enabled, bound) in [(false, true), (true, false)] {
        let (mut ui, log) = setup(enabled, bound);
        let mut bridge = Controls::default();
        let window = snapshot(&mut bridge, &mut ui, VIEWPORT);
        let edit = set(&bridge, 12.);
        let node = window.control(edit.target_node).unwrap();
        assert_eq!(node.role(), Role::Slider);
        assert!(node.is_disabled() && !node.supports_action(Action::SetValue));
        assert_eq!(node.numeric_value(), Some(48.));
        assert!(
            bridge
                .dispatch(&mut ui, VIEWPORT.size, &edit, false, true)
                .is_err()
        );
        assert!(log.borrow().is_empty());
    }
}

#[test]
fn absolute_and_relative_commands_share_the_latest_retained_range() {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let log = calls.clone();
    let mut registry = UiBehaviorRegistry::default();
    registry.on_slider_value(CHECK, move |n| log.borrow_mut().push(n));
    let slider = Slider::new(CHECK, 96).unwrap();
    let (tree, _) = column::<()>(WidgetId::new(0))
        .child(
            slider
                .widget()
                .with_constraints(row())
                .with_accessible_label("Время"),
        )
        .build()
        .unwrap();
    let mut ui = app(tree).with_behaviors(registry);
    let mut bridge = Controls::default();
    snapshot(&mut bridge, &mut ui, VIEWPORT);
    let edit = set(&bridge, 47.);
    let inc = request(&bridge, CHECK, Action::Increment);
    for command in [&edit, &inc, &inc] {
        bridge
            .dispatch(&mut ui, VIEWPORT.size, command, false, true)
            .unwrap();
        assert!(bridge.changed(&ui, VIEWPORT.size));
        let current = snapshot(&mut bridge, &mut ui, VIEWPORT);
        let value = current
            .control(edit.target_node)
            .unwrap()
            .numeric_value()
            .unwrap();
        assert_eq!(value, f64::from(*calls.borrow().last().unwrap()));
    }
    assert_eq!(*calls.borrow(), [47, 48, 49]);
}
