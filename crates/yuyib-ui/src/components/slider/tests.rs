use super::*;
use crate::{
    Dimension, KeyboardInput, LayoutConstraints, PointerInput, UiAction, UiInputState, UiResponse,
    UiTree, components::column, handle_input, handle_keyboard_input, layout_with_input_state,
};
use PointerInput::{Move, PrimaryDown, PrimaryUp};
use SliderAction::{Cancelled, Changed, Committed};

const ID: WidgetId = WidgetId::new(12);
const SIZE: Size = Size::new(113, 24);

#[test]
fn slider_range_checks_both_limits_and_matches_keyboard_pages() {
    assert_eq!(UiSliderRange::new(0, 0), None);
    assert_eq!(UiSliderRange::new(1, 0), None);
    assert_eq!(UiSliderRange::new(101, 100), None);
    assert_eq!(UiSliderRange::new(u32::MAX, u32::MAX - 1), None);
    for (steps, jump) in [(1, 1), (10, 1), (11, 2), (u32::MAX, 429_496_730)] {
        let maximum = UiSliderRange::new(steps, steps).unwrap();
        assert_eq!(maximum.value(), steps);
        assert_eq!(maximum.steps(), steps);
        assert_eq!(maximum.jump(), jump);
        assert_eq!(maximum.navigated(Navigation::Right), Some(steps));
        assert_eq!(maximum.navigated(Navigation::PageUp), Some(steps));
        assert_eq!(maximum.navigated(Navigation::PageDown), Some(steps - jump));
        assert_eq!(maximum.navigated(Navigation::Escape), None);
        let mut slider = Slider::new(ID, steps).unwrap();
        assert_eq!(slider.widget().slider_range(), UiSliderRange::new(0, steps));
        assert!(slider.navigate(Navigation::PageUp));
        assert_eq!(slider.value(), maximum.jump());
        slider.set_value(steps);
        assert_eq!(slider.widget().slider_range(), Some(maximum));
    }
}

#[test]
fn slider_range_is_a_custom_widget_snapshot_including_preview_and_disabled_value() {
    let range = UiSliderRange::new(25, 100).unwrap();
    let button = Widget::button(ID, "Volume");
    assert_eq!(button.clone().with_slider_range(range), button);
    assert_eq!(
        Widget::custom(ID, LayoutKind::Absolute).slider_range(),
        None
    );
    let mut t = TestSlider::new(100, 25, SIZE);
    let first = t.slider.widget().with_accessible_label("Volume");
    assert_eq!(first.accessible_label(), Some("Volume"));
    assert_eq!(first.slider_range(), Some(range));
    assert_eq!(t.mouse(PrimaryDown(Point::new(96, 12))), [Changed(90)]);
    let preview = t.slider.widget();
    assert_eq!(preview.slider_range(), UiSliderRange::new(90, 100));
    assert_eq!(first.slider_range(), Some(range));
    assert!(t.slider.set_enabled(false));
    let disabled = t.slider.widget();
    assert!(!disabled.enabled());
    assert_eq!(disabled.slider_range(), Some(range));
    assert_eq!(disabled.accessible_label(), None);
    let mut tree = mount(&t.slider);
    assert!(tree.slider_range_mut(WidgetId::new(1)).is_none());
    assert!(tree.slider_range_mut(WidgetId::new(99)).is_none());
    let updated = UiSliderRange::new(26, 100).unwrap();
    *tree.slider_range_mut(ID).unwrap() = updated;
    assert_eq!(tree.root().children()[0].slider_range(), Some(updated));
    assert!(!tree.root().children()[0].enabled());
    assert_eq!(t.slider.value(), 25);
}

#[test]
fn slider_value_dispatch_checks_range_replaces_owner_and_keeps_input_separate() {
    use crate::UiBehaviorRegistry;
    use std::{cell::RefCell, rc::Rc};

    let mut t = TestSlider::new(100, 25, SIZE);
    let range = t.slider.widget().slider_range().unwrap();
    let mut registry = UiBehaviorRegistry::default();
    let events = Rc::new(RefCell::new(Vec::new()));
    let press = events.clone();
    let activation = events.clone();
    registry
        .on_press(ID, move |_| press.borrow_mut().push("press"))
        .on_activate(ID, move |_| activation.borrow_mut().push("activate"));
    assert!(!registry.has_slider_handler(ID));
    assert!(!registry.dispatch_slider_value(ID, range, 50));

    let values = Rc::new(RefCell::new(Vec::new()));
    let received = values.clone();
    registry
        .on_slider_value(ID, |_| panic!("replaced owner"))
        .on_slider_value(ID, move |value| received.borrow_mut().push(value));
    let other = WidgetId::new(13);
    assert!(registry.has_slider_handler(ID));
    assert!(!registry.has_slider_handler(other));
    assert!(!registry.dispatch_slider_value(other, range, 50));
    assert!(!registry.dispatch_slider_value(ID, range, 101));
    assert!(values.borrow().is_empty());
    for value in [0, 25, 100] {
        assert!(registry.dispatch_slider_value(ID, range, value));
    }
    assert_eq!(*values.borrow(), [0, 25, 100]);
    assert!(events.borrow().is_empty());

    let layout = layout_with_input_state(&t.tree, t.size, &t.state).unwrap();
    let at = Point::new(31, 12);
    for input in [PrimaryDown(at), PrimaryUp(at)] {
        registry.dispatch(&handle_input(&t.tree, &layout, &mut t.state, input).unwrap());
    }
    registry.dispatch(
        &handle_keyboard_input(&t.tree, &layout, &mut t.state, KeyboardInput::Enter).unwrap(),
    );
    assert_eq!(*events.borrow(), ["press", "activate"]);
    assert_eq!(*values.borrow(), [0, 25, 100]);
}

#[test]
fn discrete_keys_and_pages_saturate_without_wrapping() {
    use Navigation::{Down, End, Escape, Home, Left, PageDown, PageUp, Right, Up};
    assert!(Slider::new(ID, 0).is_none());
    let mut slider = Slider::new(ID, 11).unwrap();
    assert_eq!(slider.steps(), 11);
    assert_eq!(slider.value(), 0);
    for key in [Down, Left, Home, PageDown, Escape] {
        assert!(!slider.navigate(key));
    }
    for (key, value) in [
        (Up, 1),
        (Right, 2),
        (PageUp, 4),
        (Down, 3),
        (Left, 2),
        (PageDown, 0),
        (End, 11),
        (Home, 0),
    ] {
        assert!(slider.navigate(key));
        assert_eq!(slider.value(), value);
    }
    assert!(slider.set_value(u32::MAX));
    assert_eq!(slider.value(), 11);
    assert!(!slider.set_value(12));
    let mut large = Slider::new(ID, u32::MAX).unwrap();
    assert!(large.navigate(PageUp));
    assert_eq!(large.value(), 429_496_730);
    large.set_value(u32::MAX - 1);
    assert!(large.navigate(PageUp));
    for key in [Right, Up, PageUp, End] {
        assert!(!large.navigate(key));
        assert_eq!(large.value(), u32::MAX);
    }
}

#[test]
fn handle_stays_inside_and_round_trips_when_each_step_has_a_pixel() {
    for width in 2..70 {
        for height in [1, 2, 13, 24] {
            let bounds = Rect {
                origin: Point::new(-19, -12),
                size: Size::new(width, height),
            };
            for steps in [1, 3, 10, 55] {
                let mut slider = Slider::new(ID, steps).unwrap();
                let track = slider.projection(bounds).unwrap().track();
                assert!(track.size.width >= 2);
                for value in 0..=steps {
                    slider.set_value(value);
                    let p = slider.projection(bounds).unwrap();
                    let handle = p.handle_bounds();
                    assert!(track.contains(p.handle()));
                    assert!(handle.contains(p.handle()));
                    assert!(bounds.contains(handle.origin));
                    assert!(bounds.contains(Point::new(
                        handle.origin.x + to_i32(handle.size.width - 1),
                        handle.origin.y + to_i32(handle.size.height - 1),
                    )));
                    if steps < track.size.width {
                        assert_eq!(p.value_at(p.handle()), value);
                    }
                }
                let p = slider.projection(bounds).unwrap();
                assert_eq!(p.value_at(track.origin), 0);
                assert_eq!(p.handle().x, track.origin.x + to_i32(track.size.width - 1));
                assert_eq!(p.value_at(p.handle()), steps);
            }
        }
    }
}

#[test]
fn projection_checks_both_axes_and_clamps_extreme_signed_positions() {
    let mut slider = Slider::new(ID, u32::MAX).unwrap();
    for (origin, size) in [
        (Point::default(), Size::new(0, 24)),
        (Point::default(), Size::new(1, 24)),
        (Point::default(), Size::new(10, 0)),
        (Point::new(i32::MAX - 1, 0), SIZE),
        (Point::new(0, i32::MAX), SIZE),
        (Point::new(i32::MIN, 0), Size::new(u32::MAX, 1)),
        (Point::new(0, i32::MIN), Size::new(2, u32::MAX)),
    ] {
        assert_eq!(slider.projection(Rect { origin, size }), None);
    }
    let area = Rect {
        origin: Point::new(i32::MIN, i32::MIN),
        size: Size::new(i32::MAX as u32, i32::MAX as u32),
    };
    slider.set_value(u32::MAX);
    let p = slider.projection(area).unwrap();
    assert_eq!(p.bounds(), area);
    assert_eq!(p.handle().x, -8);
    assert_eq!(p.value_at(Point::new(i32::MIN, i32::MAX)), 0);
    assert_eq!(p.value_at(Point::new(i32::MAX, i32::MIN)), u32::MAX);
    assert_eq!(p.value_at(p.handle()), u32::MAX);
}

struct TestSlider {
    slider: Slider,
    tree: UiTree,
    size: Size,
    state: UiInputState,
}

fn mount(slider: &Slider) -> UiTree {
    let widget = slider.widget().with_constraints(
        LayoutConstraints::auto()
            .with_width(Dimension::Fill)
            .with_height(Dimension::Fill),
    );
    column::<()>(WidgetId::new(1))
        .child(widget)
        .build()
        .unwrap()
        .0
}

impl TestSlider {
    fn new(steps: u32, value: u32, size: Size) -> Self {
        let mut slider = Slider::new(ID, steps).unwrap();
        slider.set_value(value);
        Self {
            tree: mount(&slider),
            slider,
            size,
            state: UiInputState::default(),
        }
    }

    fn send(&mut self, response: &UiResponse) -> Vec<SliderAction> {
        response
            .actions()
            .iter()
            .filter_map(|action| match *action {
                UiAction::Custom(event) => self.slider.handle(event),
                _ => None,
            })
            .collect()
    }

    fn mouse(&mut self, event: PointerInput) -> Vec<SliderAction> {
        let layout = layout_with_input_state(&self.tree, self.size, &self.state).unwrap();
        let response = handle_input(&self.tree, &layout, &mut self.state, event).unwrap();
        self.send(&response)
    }

    fn key(&mut self, key: KeyboardInput) -> Vec<SliderAction> {
        let layout = layout_with_input_state(&self.tree, self.size, &self.state).unwrap();
        let response = handle_keyboard_input(&self.tree, &layout, &mut self.state, key).unwrap();
        self.send(&response)
    }
}

#[test]
fn track_preview_captures_outside_and_each_release_commits_exactly_once() {
    let mut t = TestSlider::new(100, 25, SIZE);
    let track = Point::new(96, 12);
    assert_eq!(t.mouse(PrimaryDown(track)), [Changed(90)]);
    assert_eq!(t.state.focused(), Some(ID));
    assert_eq!(t.mouse(PrimaryUp(track)), [Committed(90)]);
    assert!(!t.slider.dragging());
    assert_eq!(t.mouse(PrimaryDown(Point::new(0, 12))), [Changed(0)]);
    let far = Point::new(i32::MAX, i32::MIN);
    assert_eq!(t.mouse(Move(far)), [Changed(100)]);
    assert_eq!(t.state.pressed(), Some(ID));
    assert!(t.mouse(Move(far)).is_empty());
    assert_eq!(
        t.mouse(PrimaryUp(Point::new(i32::MIN, i32::MAX))),
        [Committed(0)]
    );
    assert_eq!(t.slider.value(), 0);
    assert_eq!(t.state.pressed(), None);
    assert!(t.mouse(Move(track)).is_empty());
}

#[test]
fn off_centre_grab_keeps_its_offset_and_ignores_competing_keys() {
    let mut t = TestSlider::new(100, 50, SIZE);
    let grab = Point::new(62, 12);
    assert!(t.mouse(PrimaryDown(grab)).is_empty());
    assert!(t.slider.dragging());
    assert_eq!(t.slider.value(), 50);
    assert!(!t.slider.navigate(Navigation::Right));
    assert!(t.key(KeyboardInput::Enter).is_empty());
    assert!(t.mouse(Move(Point::new(62, -99))).is_empty());
    assert_eq!(t.mouse(Move(Point::new(72, -99))), [Changed(60)]);
    assert!(!t.slider.set_value(60));
    assert_eq!(t.mouse(Move(grab)), [Changed(50)]);
    assert_eq!(t.mouse(PrimaryUp(Point::new(42, 12))), [Committed(30)]);
    assert_eq!(t.slider.value(), 30);
}

#[test]
fn dense_ranges_keep_the_exact_value_across_repeated_round_trips() {
    let original = 2_345_678_901;
    let mut t = TestSlider::new(u32::MAX, original, Size::new(9, 5));
    let grab = Point::new(5, 2);
    assert!(t.mouse(PrimaryDown(grab)).is_empty());
    for _ in 0..3 {
        assert_eq!(
            t.mouse(Move(Point::new(4, 2))),
            [Changed(original - 1_073_741_824)]
        );
        assert_eq!(t.mouse(Move(Point::new(i32::MIN, 2))), [Changed(0)]);
        assert_eq!(t.mouse(Move(Point::new(i32::MAX, 2))), [Changed(u32::MAX)]);
        assert_eq!(t.mouse(Move(grab)), [Changed(original)]);
    }
    assert_eq!(t.mouse(PrimaryUp(grab)), [Committed(original)]);
    let mut tiny = TestSlider::new(100, 37, Size::new(2, 1));
    let left = Point::new(0, 0);
    assert!(tiny.mouse(PrimaryDown(left)).is_empty());
    assert_eq!(tiny.mouse(Move(Point::new(1, 0))), [Changed(100)]);
    assert_eq!(tiny.mouse(Move(Point::new(-1, 0))), [Changed(0)]);
    assert_eq!(tiny.mouse(PrimaryUp(left)), [Committed(37)]);
}

#[test]
fn escape_blur_reflow_and_model_updates_retire_the_old_capture() {
    let mut t = TestSlider::new(100, 30, SIZE);
    let at = Point::new(86, 12);
    assert_eq!(t.mouse(PrimaryDown(at)), [Changed(80)]);
    assert!(t.slider.navigate(Navigation::Escape));
    assert_eq!(t.slider.value(), 30);
    assert!(!t.slider.cancel_pointer());
    assert!(t.mouse(PrimaryUp(at)).is_empty());
    assert_eq!(t.mouse(PrimaryDown(at)), [Changed(80)]);
    t.state.clear();
    assert!(t.slider.cancel_pointer());
    assert_eq!(t.slider.value(), 30);
    assert_eq!(t.mouse(PrimaryDown(at)), [Changed(80)]);
    t.size = Size::new(150, 24);
    assert_eq!(t.mouse(PrimaryUp(at)), [Cancelled(30)]);
    assert_eq!(t.slider.value(), 30);
    t.size = SIZE;
    assert_eq!(t.mouse(PrimaryDown(at)), [Changed(80)]);
    assert!(t.slider.set_value(40));
    assert!(t.mouse(PrimaryUp(at)).is_empty());
    assert_eq!(t.slider.value(), 40);
}

#[test]
fn activation_requires_an_enabled_idle_slider_and_the_right_id() {
    let mut t = TestSlider::new(100, 30, SIZE);
    assert!(t.key(KeyboardInput::Tab).is_empty());
    assert_eq!(t.state.focused(), Some(ID));
    assert!(t.slider.navigate(Navigation::Right));
    assert_eq!(t.key(KeyboardInput::Enter), [Committed(31)]);
    assert_eq!(t.key(KeyboardInput::Space), [Committed(31)]);
    assert_eq!(
        t.slider.handle(UiCustomEvent::Activated(WidgetId::new(6))),
        None
    );
    let at = Point::new(86, 12);
    assert_eq!(t.mouse(PrimaryDown(at)), [Changed(80)]);
    assert!(t.slider.set_enabled(false));
    assert_eq!(t.slider.value(), 31);
    assert!(!t.slider.enabled());
    assert!(!t.slider.widget().enabled());
    assert!(!t.slider.set_enabled(false));
    assert!(!t.slider.navigate(Navigation::End));
    assert_eq!(t.slider.handle(UiCustomEvent::Activated(ID)), None);
    assert!(t.mouse(PrimaryUp(at)).is_empty());
    t.tree = mount(&t.slider);
    assert!(t.key(KeyboardInput::Tab).is_empty());
    assert_eq!(t.state.focused(), None);
    assert!(t.mouse(PrimaryDown(at)).is_empty());
    assert_eq!(t.state.pressed(), None);
    assert!(t.slider.set_value(99));
    assert!(t.slider.set_enabled(true));
    assert_eq!(
        t.slider.handle(UiCustomEvent::Activated(ID)),
        Some(Committed(99))
    );
}
