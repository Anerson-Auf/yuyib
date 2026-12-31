use super::*;
use std::{cell::RefCell, num::NonZeroU32, time::Duration};
use yuyib_input::UiDpiPolicy;
use yuyib_platform::winit::{
    dpi::PhysicalPosition,
    event::{ElementState, MouseButton},
    keyboard::KeyCode,
};
use yuyib_ui::{
    Dimension, LayoutConstraints, LayoutKind, Point, UiBehaviorRegistry, UiBuilder, Widget,
    components::{ListKeys, Slider, UniformList, column},
};

const VIEW: UiSize = UiSize::new(240, 48);
const ROOT: WidgetId = WidgetId::new(1);
const LEVEL: WidgetId = WidgetId::new(2);
const OTHER: WidgetId = WidgetId::new(3);
const LIST: WidgetId = WidgetId::new(4);

fn adapter() -> WinitUiAdapter {
    WinitUiAdapter::new(UiDpiPolicy::PhysicalPixels).unwrap()
}

fn bounds() -> LayoutConstraints {
    LayoutConstraints::auto()
        .with_width(Dimension::Fill)
        .with_height(Dimension::Points(24))
}

fn slider(id: WidgetId) -> Widget {
    Slider::new(id, 12)
        .unwrap()
        .widget()
        .with_constraints(bounds())
}

#[test]
fn tab_then_consecutive_keys_read_back_the_typed_model_and_only_refresh_on_change() {
    use Navigation::{End, Escape, Home, Left, PageDown, Right};
    let model = Rc::new(RefCell::new(Slider::new(LEVEL, 12).unwrap()));
    let values = Rc::new(RefCell::new(Vec::new()));
    let log = values.clone();
    let writer = model.clone();
    let mut behaviors = UiBehaviorRegistry::default();
    behaviors
        .on_activate(LEVEL, |_| panic!("unexpected activation"))
        .on_slider_value(LEVEL, move |value| {
            log.borrow_mut().push(value);
            // The application snaps the first request to its minimum audible level.
            writer
                .borrow_mut()
                .set_value(if value == 1 { 4 } else { value });
        });
    let reader = model.clone();
    let mut ui = ApplicationUi::from_components(adapter(), VIEW, move |command, _, _| {
        assert!(command.is_none());
        Ok(column::<()>(ROOT).child(reader.borrow().widget().with_constraints(bounds())))
    })
    .unwrap()
    .with_behaviors(behaviors);
    assert!(!ui.navigate_slider(VIEW, Right).unwrap());
    let _ = ui
        .input
        .as_mut()
        .unwrap()
        .adapter
        .handle_key_code(KeyCode::Tab.into(), ElementState::Pressed);
    ui.update_input(VIEW, Duration::ZERO).unwrap();
    assert_eq!(ui.input_state().unwrap().focused(), Some(LEVEL));

    assert!(ui.navigate_slider(VIEW, Left).unwrap());
    assert!(!ui.components_dirty());
    assert!(ui.navigate_slider(VIEW, Right).unwrap());
    assert!(ui.components_dirty());
    // A second source still holds the old snapshot until the typed remount.
    assert!(!ui.change_slider_value(LEVEL, |_| Some(1)));
    assert_eq!(*values.borrow(), [1]);
    assert!(!ui.navigate_slider(VIEW, Escape).unwrap());
    assert!(ui.components_dirty());
    assert!(ui.navigate_slider(VIEW, Right).unwrap());
    assert_eq!(*values.borrow(), [1, 5]);
    assert!(ui.navigate_slider(VIEW, End).unwrap());
    assert!(ui.navigate_slider(VIEW, Right).unwrap());
    assert!(!ui.components_dirty());
    assert!(ui.navigate_slider(VIEW, PageDown).unwrap());
    assert!(ui.navigate_slider(VIEW, Home).unwrap());
    assert!(ui.navigate_slider(VIEW, Home).unwrap());
    assert_eq!(*values.borrow(), [1, 5, 12, 10, 0]);
    assert!(!ui.components_dirty());
    assert_eq!(ui.input_state().unwrap().focused(), Some(LEVEL));

    model.borrow_mut().set_enabled(false);
    ui.component_refresh().unwrap().request();
    assert!(!ui.navigate_slider(VIEW, Right).unwrap());
    assert_eq!(ui.input_state().unwrap().focused(), None);
    assert!(!ui.focus_control(VIEW, LEVEL).unwrap());
    assert_eq!(model.borrow().value(), 0);
}

#[test]
fn absolute_requests_reject_stale_or_invalid_targets_and_deliver_each_change_once() {
    let tree = UiBuilder::new(ROOT, LayoutKind::Column)
        .child(slider(LEVEL))
        .child(slider(OTHER))
        .build()
        .unwrap();
    let values = Rc::new(RefCell::new(Vec::new()));
    let log = values.clone();
    let mut behaviors = UiBehaviorRegistry::default();
    behaviors
        .on_slider_value(LEVEL, move |value| log.borrow_mut().push(value))
        .on_slider_value(LIST, |_| panic!("unmounted slider"));
    let mut ui = ApplicationUi::new(tree).with_behaviors(behaviors);
    #[cfg(all(windows, feature = "windows-accessibility"))]
    let revision = ui.tree_revision;
    let initial = UiSliderRange::new(0, 12).unwrap();
    let maximum = UiSliderRange::new(12, 12).unwrap();
    let request =
        |expected, value| move |mounted: UiSliderRange| (mounted == expected).then_some(value);
    assert!(!ui.change_slider_value(OTHER, |_| panic!("missing handler")));
    assert!(!ui.change_slider_value(LIST, |_| panic!("missing widget")));
    assert!(!ui.change_slider_value(LEVEL, |_| Some(13)));
    assert!(ui.change_slider_value(LEVEL, request(initial, 0)));
    assert!(values.borrow().is_empty());
    assert!(ui.change_slider_value(LEVEL, request(initial, 12)));
    assert!(!ui.change_slider_value(LEVEL, request(initial, 6)));
    assert!(ui.change_slider_value(LEVEL, request(maximum, 12)));
    assert!(ui.change_slider_value(LEVEL, |range| range.navigated(Navigation::Right)));
    assert_eq!(*values.borrow(), [12]);
    #[cfg(all(windows, feature = "windows-accessibility"))]
    assert_eq!(ui.tree_revision, revision.wrapping_add(1));
}

#[test]
fn retained_slider_advances_without_replacing_the_tree_and_respects_physical_clipping() {
    let named = slider(LEVEL)
        .with_accessible_label("Volume")
        .with_constraints(
            bounds()
                .with_width(Dimension::Points(48))
                .with_absolute_position(Point::new(100, 0)),
        );
    let tree = UiBuilder::new(ROOT, LayoutKind::Absolute)
        .child(named)
        .build()
        .unwrap();
    let values = Rc::new(RefCell::new(Vec::new()));
    let log = values.clone();
    let mut behaviors = UiBehaviorRegistry::default();
    behaviors.on_slider_value(LEVEL, move |value| log.borrow_mut().push(value));
    let dpi = WinitUiAdapter::new(UiDpiPolicy::LogicalPixels { scale_factor: 1.5 }).unwrap();
    let active = Rc::new(Cell::new(true));
    let mut ui = ApplicationUi::new(tree)
        .with_active_flag(active.clone())
        .with_winit_input(dpi, |_| {})
        .with_behaviors(behaviors);
    assert!(ui.focus_control(VIEW, LEVEL).unwrap());
    assert!(ui.navigate_slider(VIEW, Navigation::Right).unwrap());
    let before = ui.input_state().unwrap().clone();
    for size in [
        UiSize::new(0, 48),
        UiSize::new(240, 0),
        UiSize::new(150, 48),
    ] {
        assert!(!ui.navigate_slider(size, Navigation::Right).unwrap());
    }
    active.set(false);
    assert!(!ui.navigate_slider(VIEW, Navigation::Right).unwrap());
    active.set(true);
    assert_eq!(ui.input_state(), Some(&before));
    // With ceil(151 / 1.5) = 101 logical pixels one pixel is visible.
    assert!(
        ui.navigate_slider(UiSize::new(151, 48), Navigation::Up)
            .unwrap()
    );
    assert_eq!(*values.borrow(), [1, 2]);
}

#[test]
fn missing_handler_other_focus_and_non_leaf_targets_do_not_consume_keys() {
    let branch = Widget::custom(LEVEL, LayoutKind::Column)
        .with_constraints(bounds())
        .with_slider_range(UiSliderRange::new(0, 12).unwrap())
        .with_children(vec![Widget::label(OTHER, "Child")]);
    for target in [
        Widget::button(LEVEL, "Button").with_constraints(bounds()),
        Widget::custom(LEVEL, LayoutKind::Column).with_constraints(bounds()),
        branch,
    ] {
        let tree = UiBuilder::new(ROOT, LayoutKind::Column)
            .child(target)
            .child(slider(LIST))
            .build()
            .unwrap();
        let mut behaviors = UiBehaviorRegistry::default();
        behaviors.on_slider_value(LEVEL, |_| panic!("invalid target"));
        let mut ui = ApplicationUi::new(tree)
            .with_winit_input(adapter(), |_| {})
            .with_behaviors(behaviors);
        for id in [LEVEL, LIST] {
            assert!(ui.focus_control(VIEW, id).unwrap());
            let before = ui.input_state().unwrap().clone();
            for key in [Navigation::Left, Navigation::Right] {
                assert!(!ui.navigate_slider(VIEW, key).unwrap());
            }
            assert_eq!(ui.input_state(), Some(&before));
        }
    }
}

#[test]
fn pending_pointer_events_and_live_capture_block_slider_keys_until_release() {
    let mut behaviors = UiBehaviorRegistry::default();
    let values = Rc::new(RefCell::new(Vec::new()));
    let log = values.clone();
    behaviors.on_slider_value(LEVEL, move |value| log.borrow_mut().push(value));
    let mut ui = ApplicationUi::from_components(adapter(), VIEW, |_, _, _| {
        Ok(column::<()>(ROOT).child(slider(LEVEL)))
    })
    .unwrap()
    .with_behaviors(behaviors);
    assert!(ui.focus_control(VIEW, LEVEL).unwrap());
    let _ = ui
        .input
        .as_mut()
        .unwrap()
        .adapter
        .handle_cursor_position(PhysicalPosition::new(8., 8.))
        .unwrap();
    for state in [ElementState::Pressed, ElementState::Released] {
        let _ = ui
            .input
            .as_mut()
            .unwrap()
            .adapter
            .handle_mouse_button(state, MouseButton::Left);
        assert!(!ui.navigate_slider(VIEW, Navigation::Right).unwrap());
        ui.update_input(VIEW, Duration::ZERO).unwrap();
        if state == ElementState::Pressed {
            assert_eq!(ui.input_state().unwrap().pressed(), Some(LEVEL));
            assert!(!ui.navigate_slider(VIEW, Navigation::Right).unwrap());
            assert!(!ui.navigate_slider(VIEW, Navigation::Escape).unwrap());
            assert_eq!(ui.input_state().unwrap().pressed(), Some(LEVEL));
        }
    }
    assert!(ui.navigate_slider(VIEW, Navigation::Right).unwrap());
    assert_eq!(*values.borrow(), [1]);
}

#[test]
fn refresh_cannot_redirect_a_slider_key_to_a_replacement_row() {
    let keys = Rc::new(RefCell::new(ListKeys::new(vec![LEVEL, OTHER]).unwrap()));
    let model = keys.clone();
    let values = Rc::new(RefCell::new(Vec::new()));
    let mut behaviors = UiBehaviorRegistry::default();
    for id in [LEVEL, OTHER] {
        let log = values.clone();
        behaviors.on_slider_value(id, move |value| log.borrow_mut().push((id, value)));
    }
    let mut ui = ApplicationUi::from_components(adapter(), VIEW, move |_, state, size| {
        let order = model.borrow();
        let list = UniformList::new(LIST, order.len(), NonZeroU32::new(24).unwrap(), size.height)?;
        Ok(column::<()>(ROOT).child(list.keyed_rows(state, &order, |_, id| slider(id))?))
    })
    .unwrap()
    .with_behaviors(behaviors);
    assert!(ui.focus_control(VIEW, LEVEL).unwrap());
    *keys.borrow_mut() = ListKeys::new(vec![OTHER]).unwrap();
    ui.component_refresh().unwrap().request();
    assert!(!ui.navigate_slider(VIEW, Navigation::Right).unwrap());
    assert_eq!(ui.input_state().unwrap().focused(), Some(OTHER));
    assert!(values.borrow().is_empty());
    assert!(ui.navigate_slider(VIEW, Navigation::Right).unwrap());
    assert_eq!(*values.borrow(), [(OTHER, 1)]);
}

#[test]
fn refreshed_hover_uses_the_current_layout_without_inventing_a_press_or_stealing_focus() {
    let swapped = Rc::new(Cell::new(false));
    let order = swapped.clone();
    let mut ui = ApplicationUi::from_components(adapter(), VIEW, move |cmd, _, _| {
        assert!(cmd.is_none());
        let [a, b] = if order.get() {
            [OTHER, LEVEL]
        } else {
            [LEVEL, OTHER]
        };
        Ok(column::<()>(ROOT).child(slider(a)).child(slider(b)))
    })
    .unwrap();
    assert!(ui.focus_control(VIEW, LEVEL).unwrap());
    assert!(!ui.refresh_hover(VIEW).unwrap());
    let _ = ui
        .input
        .as_mut()
        .unwrap()
        .adapter
        .handle_cursor_position(PhysicalPosition::new(12., 12.))
        .unwrap();
    assert!(!ui.refresh_hover(VIEW).unwrap(), "platform events go first");
    ui.update_input(VIEW, Duration::ZERO).unwrap();
    assert_eq!(ui.input_state().unwrap().hovered(), Some(LEVEL));
    assert!(!ui.refresh_hover(VIEW).unwrap());
    let refresh = ui.component_refresh().unwrap();
    for (reverse, expected) in [(false, LEVEL), (true, OTHER)] {
        swapped.set(reverse);
        refresh.request();
        ui.layout_for(VIEW).unwrap();
        assert_eq!(ui.input_state().unwrap().hovered(), None);
        assert!(ui.refresh_hover(VIEW).unwrap());
        assert_eq!(ui.input_state().unwrap().hovered(), Some(expected));
        assert_eq!(ui.input_state().unwrap().focused(), Some(LEVEL));
        assert_eq!(ui.input_state().unwrap().pressed(), None);
        assert!(!ui.refresh_hover(VIEW).unwrap());
    }
    let _ = ui
        .input
        .as_mut()
        .unwrap()
        .adapter
        .handle_mouse_button(ElementState::Pressed, MouseButton::Left);
    ui.update_input(VIEW, Duration::ZERO).unwrap();
    assert!(!ui.refresh_hover(VIEW).unwrap());
    assert_eq!(ui.input_state().unwrap().pressed(), Some(OTHER));
    let _ = ui.input.as_mut().unwrap().adapter.handle_cursor_left();
    ui.update_input(VIEW, Duration::ZERO).unwrap();
    assert!(!ui.refresh_hover(VIEW).unwrap());
    assert_eq!(ui.input_state().unwrap().hovered(), None);
}
