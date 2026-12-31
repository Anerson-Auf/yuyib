use super::*;
use std::{cell::RefCell, num::NonZeroU32, time::Duration};
use yuyib_input::UiDpiPolicy;
use yuyib_platform::winit::{
    dpi::PhysicalPosition,
    event::{ElementState, MouseButton},
};
use yuyib_ui::{
    Dimension, LayoutConstraints, LayoutKind, UiBehaviorRegistry, UiBuilder, Widget,
    components::{ListKeys, SliderWheel, UniformList, column},
};

const VIEW: UiSize = UiSize::new(240, 48);
const ROOT: WidgetId = WidgetId::new(1);
const LEVEL: WidgetId = WidgetId::new(2);
const OTHER: WidgetId = WidgetId::new(3);

fn adapter() -> WinitUiAdapter {
    WinitUiAdapter::new(UiDpiPolicy::PhysicalPixels).unwrap()
}

fn slider(id: WidgetId, value: u32) -> Widget {
    Widget::custom(id, LayoutKind::Absolute)
        .with_slider_range(UiSliderRange::new(value, 12).unwrap())
        .with_constraints(
            LayoutConstraints::auto()
                .with_width(Dimension::Fill)
                .with_height(Dimension::Points(24)),
        )
}

fn retained(log: Rc<RefCell<Vec<u32>>>) -> ApplicationUi {
    let tree = UiBuilder::new(ROOT, LayoutKind::Column)
        .child(slider(LEVEL, 10))
        .child(slider(OTHER, 0))
        .build()
        .unwrap();
    let mut behaviors = UiBehaviorRegistry::default();
    behaviors.on_slider_value(LEVEL, move |v| log.borrow_mut().push(v));
    ApplicationUi::new(tree)
        .with_winit_input(adapter(), |_| {})
        .with_behaviors(behaviors)
}

fn queue_move(ui: &mut ApplicationUi, y: f64) {
    let _ = ui
        .input
        .as_mut()
        .unwrap()
        .adapter
        .handle_cursor_position(PhysicalPosition::new(12., y))
        .unwrap();
}

fn focus_and_hover(ui: &mut ApplicationUi) {
    assert!(ui.focus_control(VIEW, LEVEL).unwrap());
    queue_move(ui, 12.);
    ui.update_input(VIEW, Duration::ZERO).unwrap();
    assert_eq!(ui.input_state().unwrap().hovered(), Some(LEVEL));
}

#[test]
fn retained_wheel_consumes_fractions_and_limits_only_on_the_bound_target() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut ui = retained(log.clone());
    let mut wheel = SliderWheel::default();
    queue_move(&mut ui, 12.);
    ui.update_input(VIEW, Duration::ZERO).unwrap();
    assert!(!ui.scroll_slider(VIEW, &mut wheel, 1.).unwrap());
    assert!(ui.focus_control(VIEW, LEVEL).unwrap());
    #[cfg(all(windows, feature = "windows-accessibility"))]
    let revision = ui.tree_revision;
    for lines in [0.75, 0.25, 1., 1., -0.5, -0.5] {
        assert!(ui.scroll_slider(VIEW, &mut wheel, lines).unwrap());
    }
    assert_eq!(*log.borrow(), [11, 12, 11]);
    #[cfg(all(windows, feature = "windows-accessibility"))]
    assert_eq!(ui.tree_revision, revision.wrapping_add(3));

    queue_move(&mut ui, 36.);
    ui.update_input(VIEW, Duration::ZERO).unwrap();
    assert_eq!(ui.input_state().unwrap().hovered(), Some(OTHER));
    assert!(!ui.scroll_slider(VIEW, &mut wheel, 1.).unwrap());
    assert!(ui.focus_control(VIEW, OTHER).unwrap());
    assert!(!ui.scroll_slider(VIEW, &mut wheel, 1.).unwrap());
    assert_eq!(*log.borrow(), [11, 12, 11]);
}

#[test]
fn typed_remount_reads_the_snapped_value_and_restores_stationary_hover() {
    let model = Rc::new(Cell::new(0));
    let enabled = Rc::new(Cell::new(true));
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut behaviors = UiBehaviorRegistry::default();
    let values = log.clone();
    let writer = model.clone();
    behaviors.on_slider_value(LEVEL, move |v| {
        values.borrow_mut().push(v);
        writer.set(v.max(4));
    });
    let active = enabled.clone();
    let mut ui = ApplicationUi::from_components(adapter(), VIEW, move |_, _, _| {
        Ok(column::<()>(ROOT).child(slider(LEVEL, model.get()).with_enabled(active.get())))
    })
    .unwrap()
    .with_behaviors(behaviors);
    let mut wheel = SliderWheel::default();
    focus_and_hover(&mut ui);

    assert!(ui.scroll_slider(VIEW, &mut wheel, 1.75).unwrap());
    ui.layout_for(VIEW).unwrap();
    assert_eq!(ui.input_state().unwrap().hovered(), None);
    // The owner published 4 instead of 1. Discard the old 0.75.
    assert!(ui.scroll_slider(VIEW, &mut wheel, 0.25).unwrap());
    assert_eq!(ui.input_state().unwrap().hovered(), Some(LEVEL));
    assert_eq!(*log.borrow(), [1]);
    assert!(!ui.components_dirty());
    // An accepted request keeps its fraction through the next remount.
    for lines in [1.25, 0.5, 6., 1.] {
        ui.update_input(VIEW, Duration::ZERO).unwrap();
        assert!(ui.scroll_slider(VIEW, &mut wheel, lines).unwrap());
    }
    assert_eq!(*log.borrow(), [1, 5, 6, 12]);
    assert!(
        !ui.components_dirty(),
        "the limit must not request another refresh"
    );
    enabled.set(false);
    ui.component_refresh().unwrap().request();
    assert!(!ui.scroll_slider(VIEW, &mut wheel, -1.).unwrap());
    assert!(!ui.focus_control(VIEW, LEVEL).unwrap());
    assert_eq!(*log.borrow(), [1, 5, 6, 12]);
}

#[test]
fn pending_motion_and_pointer_capture_each_cancel_unfinished_steps() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut ui = retained(log.clone());
    let mut wheel = SliderWheel::default();
    focus_and_hover(&mut ui);
    assert!(ui.scroll_slider(VIEW, &mut wheel, 0.75).unwrap());
    queue_move(&mut ui, 13.);
    assert!(!ui.scroll_slider(VIEW, &mut wheel, 0.25).unwrap());
    ui.update_input(VIEW, Duration::ZERO).unwrap();
    assert!(ui.scroll_slider(VIEW, &mut wheel, 0.75).unwrap());
    assert!(log.borrow().is_empty());
    for state in [ElementState::Pressed, ElementState::Released] {
        let _ = ui
            .input
            .as_mut()
            .unwrap()
            .adapter
            .handle_mouse_button(state, MouseButton::Left);
        ui.update_input(VIEW, Duration::ZERO).unwrap();
        if state == ElementState::Pressed {
            assert!(!ui.scroll_slider(VIEW, &mut wheel, 0.25).unwrap());
            assert_eq!(ui.input_state().unwrap().pressed(), Some(LEVEL));
        }
    }
    assert!(ui.scroll_slider(VIEW, &mut wheel, 0.25).unwrap());
    assert!(log.borrow().is_empty());
    assert!(ui.scroll_slider(VIEW, &mut wheel, 0.75).unwrap());
    assert_eq!(*log.borrow(), [11]);
}

#[test]
fn refresh_cannot_redirect_a_wheel_event_to_the_next_keyed_row() {
    let received = Rc::new(Cell::new(None));
    let owner = received.clone();
    let mut behaviors = UiBehaviorRegistry::default();
    behaviors
        .on_slider_value(LEVEL, |_| panic!("unexpected first row request"))
        .on_slider_value(OTHER, move |v| owner.set(Some(v)));
    let keys = Rc::new(RefCell::new(ListKeys::new(vec![LEVEL, OTHER]).unwrap()));
    let order = keys.clone();
    let mut ui = ApplicationUi::from_components(adapter(), VIEW, move |_, state, size| {
        let keys = order.borrow();
        let list = UniformList::new(
            WidgetId::new(4),
            keys.len(),
            NonZeroU32::new(24).unwrap(),
            size.height,
        )?;
        Ok(column::<()>(ROOT).child(list.keyed_rows(state, &keys, |_, id| slider(id, 0))?))
    })
    .unwrap()
    .with_behaviors(behaviors);
    let mut wheel = SliderWheel::default();
    focus_and_hover(&mut ui);
    *keys.borrow_mut() = ListKeys::new(vec![OTHER]).unwrap();
    ui.component_refresh().unwrap().request();
    assert!(!ui.scroll_slider(VIEW, &mut wheel, 1.).unwrap());
    assert_eq!(ui.input_state().unwrap().focused(), Some(OTHER));
    assert_eq!(received.get(), None);
    assert!(ui.scroll_slider(VIEW, &mut wheel, 1.).unwrap());
    assert_eq!(received.take(), Some(1));

    // Reinserting the first row moves the focused slider away from the cursor.
    *keys.borrow_mut() = ListKeys::new(vec![LEVEL, OTHER]).unwrap();
    ui.component_refresh().unwrap().request();
    ui.layout_for(VIEW).unwrap();
    assert!(!ui.scroll_slider(VIEW, &mut wheel, 1.).unwrap());
    assert_eq!(ui.input_state().unwrap().focused(), Some(OTHER));
    assert_eq!(ui.input_state().unwrap().hovered(), Some(LEVEL));
    assert_eq!(received.get(), None);
}
