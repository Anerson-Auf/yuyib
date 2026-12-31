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
    for (action, publish) in [
        (edit, false),
        (inc.clone(), true),
        (set(&bridge, 96.), true),
        (inc, false),
        (set(&bridge, 0.), true),
        (dec, false),
    ] {
        assert_eq!(
            bridge
                .dispatch(&mut ui, VIEWPORT.size, &action, false, true)
                .unwrap(),
            publish
        );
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
    for request in [edit, set(&bridge, 48.)] {
        assert!(matches!(
            bridge.dispatch(&mut ui, VIEWPORT.size, &request, false, true),
            Err(ApplicationUiError::TextAccess(WindowsTextError::Control(
                UiAccessError::InputPending
            )))
        ));
    }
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

fn retained(initial: u32) -> (ApplicationUi, Rc<RefCell<Vec<u32>>>) {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let log = calls.clone();
    let mut registry = UiBehaviorRegistry::default();
    registry.on_slider_value(CHECK, move |n| log.borrow_mut().push(n));
    let mut slider = Slider::new(CHECK, 96).unwrap();
    slider.set_value(initial);
    let (tree, _) = column::<()>(WidgetId::new(0))
        .child(
            slider
                .widget()
                .with_constraints(row())
                .with_accessible_label("Время"),
        )
        .build()
        .unwrap();
    (app(tree).with_behaviors(registry), calls)
}

#[test]
fn unchanged_value_preserves_the_next_queued_request_and_editor_focus() {
    use crate::text_input::{
        host::{Field, Single, TextSurface},
        tests::bounds,
    };
    use yuyib_ui_text::TextEditor;

    for (mut ui, calls) in [retained(48), setup(true, true)] {
        let responses = Cell::new(0);
        let mut surface = Single {
            field: Rc::new(RefCell::new(Field {
                input: input("Имя", Default::default(), Default::default()),
                failure: None,
            })),
            bounds: |_: Size| bounds(),
            on_response: |_: &TextEditor, _| responses.set(responses.get() + 1),
        };
        let mut bridge = Controls::default();
        let mut first = surface.snapshot("Имя", VIEWPORT).unwrap();
        bridge.append(&mut ui, VIEWPORT, &mut first).unwrap();
        assert!(first.has_text_focus());
        // Both requests refer to one publication. The host replaces it only
        // when apply returns true, invalidating all its other queued requests.
        let same = set(&bridge, 48.);
        let next = set(&bridge, 49.);
        assert!(
            !bridge
                .apply(&mut ui, &mut surface, VIEWPORT.size, &same, false, true)
                .unwrap()
        );
        assert!(!bridge.changed(&ui, VIEWPORT.size));
        assert!(calls.borrow().is_empty());
        assert!(
            bridge
                .apply(&mut ui, &mut surface, VIEWPORT.size, &next, false, true)
                .unwrap()
        );
        assert_eq!(*calls.borrow(), [49]);
        assert!(bridge.changed(&ui, VIEWPORT.size));
        assert!(matches!(
            bridge.apply(&mut ui, &mut surface, VIEWPORT.size, &same, false, true),
            Err(ApplicationUiError::TextAccess(WindowsTextError::Action(
                AccessError::StaleSnapshot
            )))
        ));
        let mut current = surface.snapshot("Имя", VIEWPORT).unwrap();
        bridge.append(&mut ui, VIEWPORT, &mut current).unwrap();
        assert_eq!(responses.get(), 0);
        assert_eq!(current.tree().focus, first.tree().focus);
        assert_eq!(
            current.control(next.target_node).unwrap().numeric_value(),
            Some(49.)
        );
    }
}

#[test]
fn disabled_scroll_view_keeps_row_focus_and_respects_child_availability() {
    const LIST: WidgetId = WidgetId::new(7);
    const UNBOUND: WidgetId = WidgetId::new(8);
    let keys = ListKeys::new(vec![CHECK, BUTTON, UNBOUND, WidgetId::new(9)]).unwrap();
    let mut behaviors = UiBehaviorRegistry::default();
    let value = Rc::new(Cell::new(0));
    let received = value.clone();
    behaviors
        .on_slider_value(CHECK, move |v| received.set(v))
        .on_slider_value(LOCKED, |_| panic!("disabled slider"));
    let model = value.clone();
    let mut ui = ApplicationUi::from_components(adapter(), VIEWPORT.size, move |_, state, _| {
        let list = UniformList::new(LIST, keys.len(), NonZeroU32::new(24).unwrap(), 72)?;
        let rows = list.keyed_rows(state, &keys, |_, id| {
            // Keyed row roots must be focusable. A nested control can be disabled.
            if id == BUTTON {
                let locked = Slider::new(LOCKED, 96)
                    .unwrap()
                    .widget()
                    .with_accessible_label("Заблокировано")
                    .with_constraints(row())
                    .with_enabled(false);
                return Widget::custom(id, LayoutKind::Column).with_children(vec![locked]);
            }
            let mut slider = Slider::new(id, 96).unwrap();
            if id == CHECK {
                slider.set_value(model.get());
            }
            slider.widget().with_accessible_label("Уровень")
        })?;
        Ok(column::<()>(WidgetId::new(0)).child(rows.with_enabled(false)))
    })
    .unwrap()
    .with_behaviors(behaviors);
    let mut bridge = Controls::new(BTreeMap::from([(LIST, "Уровни".into())]));
    assert!(ui.control_input(VIEWPORT.size, KeyboardInput::Tab).unwrap());
    assert_eq!(ui.input_state().unwrap().focused(), Some(CHECK));
    let window = snapshot(&mut bridge, &mut ui, VIEWPORT);
    let group = window.control(bridge.visible[&LIST].node).unwrap();
    assert_eq!(group.role(), Role::List);
    assert!(!group.supports_action(Action::Focus) && !group.supports_action(Action::Click));
    let active = bridge.visible[&CHECK].node;
    assert!(group.children().contains(&active));
    assert_eq!(window.tree().focus, active);
    assert!(
        window
            .control(active)
            .unwrap()
            .supports_action(Action::SetValue)
    );
    assert!(!ui.focus_control(VIEWPORT.size, LOCKED).unwrap());
    assert!(
        !ui.cached_layout()
            .unwrap()
            .focus_order()
            .any(|id| id == LOCKED)
    );
    for id in [LOCKED, UNBOUND] {
        let node = window.control(bridge.visible[&id].node).unwrap();
        assert!(node.is_disabled());
        for action in [Action::Focus, Action::Increment] {
            assert!(!node.supports_action(action));
            let event = request(&bridge, id, action);
            assert!(matches!(
                bridge.dispatch(&mut ui, VIEWPORT.size, &event, false, true),
                Err(ApplicationUiError::TextAccess(WindowsTextError::Action(
                    AccessError::WrongTarget
                )))
            ));
        }
    }

    // At the right edge an enabled scrollbar would capture this press.
    assert!(ui.handle_window_event(&WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(318., 8.),
    }));
    flush_primary(&mut ui, ElementState::Pressed);
    assert_eq!(ui.input_state().unwrap().scroll_dragging(), None);
    assert_eq!(ui.input_state().unwrap().pressed(), Some(CHECK));
    flush_primary(&mut ui, ElementState::Released);
    let current = snapshot(&mut bridge, &mut ui, VIEWPORT);
    assert_eq!(current.tree().focus, active);
    let edit = set(&bridge, 49.);
    assert!(
        bridge
            .dispatch(&mut ui, VIEWPORT.size, &edit, false, true)
            .unwrap()
    );
    assert_eq!(value.get(), 49);
    assert_eq!(
        snapshot(&mut bridge, &mut ui, VIEWPORT).tree().focus,
        active
    );
}

#[test]
fn absolute_and_relative_commands_share_the_latest_retained_range() {
    let (mut ui, calls) = retained(0);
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
