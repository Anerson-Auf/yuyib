use super::*;

const OVER: Point = Point::new(56, 12);

fn target(id: WidgetId, steps: u32, start: u32) -> TestSlider {
    let mut slider = Slider::new(id, steps).unwrap();
    slider.set_value(start);
    let mut t = TestSlider {
        tree: mount(&slider),
        slider,
        size: SIZE,
        state: UiInputState::default(),
    };
    assert!(t.key(KeyboardInput::Tab).is_empty());
    assert!(t.mouse(Move(OVER)).is_empty());
    assert_eq!(t.state.focused(), Some(id));
    assert_eq!(t.state.hovered(), Some(id));
    t
}

#[test]
fn only_the_confirmed_mounted_value_inherits_the_fraction() {
    let first = target(ID, 100, 50);
    let range = first.tree.root().children()[0].slider_range().unwrap();
    for (id, steps, published, expected) in [
        (ID, 100, 51, 52), // accepted
        (ID, 100, 50, 50), // rejected or still showing the old snapshot
        (ID, 100, 60, 60), // changed by another input
        (ID, 120, 51, 51), // same value, different maximum
        (WidgetId::new(13), 100, 51, 51),
    ] {
        let mut wheel = SliderWheel::default();
        assert_eq!(wheel.value_for(ID, range, &first.state, 1.75), Some(51));
        let next = target(id, steps, published);
        let mounted = next.tree.root().children()[0].slider_range().unwrap();
        assert_eq!(
            wheel.value_for(id, mounted, &next.state, 0.25),
            Some(expected),
            "{id:?} {mounted:?}"
        );
    }
}

#[test]
fn mounted_wheel_distinguishes_parent_scroll_from_a_consumed_no_op() {
    let mut t = target(ID, 100, 100);
    let range = t.tree.root().children()[0].slider_range().unwrap();
    let mut wheel = SliderWheel::default();
    assert_eq!(wheel.value_for(ID, range, &t.state, 1.5), Some(100));
    assert_eq!(wheel.value_for(ID, range, &t.state, -0.75), Some(100));
    assert!(t.mouse(Move(Point::new(-1, 0))).is_empty());
    assert_eq!(wheel.value_for(ID, range, &t.state, -0.25), None);
    assert!(t.mouse(Move(OVER)).is_empty());
    assert_eq!(wheel.value_for(ID, range, &t.state, -0.25), Some(100));
    assert_eq!(wheel.value_for(ID, range, &t.state, -0.75), Some(99));
    assert_eq!(t.slider.value(), 100);
}

#[test]
fn consumes_fractions_in_both_directions_without_carrying_across_reversals() {
    let mut t = target(ID, 100, 50);
    let mut wheel = SliderWheel::default();
    let before = t.state.clone();
    for (lines, expected) in [
        (0.25, 50),
        (2.5, 52),
        (0.25, 53),
        (0.75, 53),
        (-0.25, 53),
        (-0.75, 52),
        (-2.75, 50),
        (0.5, 50),
        (0.5, 51),
    ] {
        assert!(wheel.apply(&mut t.slider, &t.state, lines));
        assert_eq!(t.slider.value(), expected);
    }
    for _ in 0..10 {
        assert!(wheel.apply(&mut t.slider, &t.state, -0.1));
    }
    assert_eq!(t.slider.value(), 50);
    assert_eq!(t.state, before);
}

#[test]
fn changes_of_id_value_or_range_and_explicit_clear_discard_partial_steps() {
    let mut wheel = SliderWheel::default();
    let mut first = target(ID, 100, 50);
    let other = WidgetId::new(13);
    let mut second = target(other, 100, 50);
    for t in [&mut first, &mut second] {
        assert!(wheel.apply(&mut t.slider, &t.state, 0.75));
        assert_eq!(t.slider.value(), 50);
    }
    assert!(second.slider.navigate(Navigation::Right));
    assert!(wheel.apply(&mut second.slider, &second.state, 0.75));
    assert_eq!(second.slider.value(), 51);
    let mut rebuilt = target(other, 120, 51);
    assert!(wheel.apply(&mut rebuilt.slider, &rebuilt.state, 0.75));
    wheel.clear();
    assert!(wheel.apply(&mut rebuilt.slider, &rebuilt.state, 0.5));
    assert_eq!(rebuilt.slider.value(), 51);
    assert!(wheel.apply(&mut rebuilt.slider, &rebuilt.state, 0.5));
    assert_eq!(rebuilt.slider.value(), 52);
}

#[test]
fn rejects_missing_hover_or_focus_disabled_and_both_phases_of_capture() {
    let mut wheel = SliderWheel::default();
    let mut t = TestSlider::new(100, 50, SIZE);
    let other = target(WidgetId::new(13), 100, 50);
    assert!(!wheel.apply(&mut t.slider, &other.state, 1.0));
    assert!(t.mouse(Move(OVER)).is_empty());
    assert!(!wheel.apply(&mut t.slider, &t.state, 1.0));
    assert!(t.key(KeyboardInput::Tab).is_empty());
    assert!(wheel.apply(&mut t.slider, &t.state, 0.75));
    assert!(t.mouse(Move(Point::new(-1, 0))).is_empty());
    assert!(!wheel.apply(&mut t.slider, &t.state, 1.0));
    assert!(t.mouse(Move(OVER)).is_empty());
    assert!(wheel.apply(&mut t.slider, &t.state, 0.75));
    assert!(t.slider.set_enabled(false));
    assert!(!wheel.apply(&mut t.slider, &t.state, 1.0));
    assert!(t.slider.set_enabled(true));
    assert!(wheel.apply(&mut t.slider, &t.state, 0.75));
    let idle = t.state.clone();
    assert!(t.mouse(PrimaryDown(OVER)).is_empty());
    assert!(t.slider.dragging());
    // The host can retire its pointer state before the slider, or vice versa.
    assert!(!wheel.apply(&mut t.slider, &idle, 1.0));
    assert!(t.slider.dragging());
    t.slider.cancel_pointer();
    assert_eq!(t.state.pressed(), Some(ID));
    assert!(!wheel.apply(&mut t.slider, &t.state, 1.0));
    assert!(t.mouse(PrimaryUp(OVER)).is_empty());
    assert!(wheel.apply(&mut t.slider, &t.state, 0.5));
    assert_eq!(t.slider.value(), 50);
}

#[test]
fn invalid_deltas_reset_and_finite_extremes_saturate_without_sticky_limits() {
    let mut t = target(ID, u32::MAX, 1);
    let mut wheel = SliderWheel::default();
    for invalid in [0.0, -0.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(wheel.apply(&mut t.slider, &t.state, 0.75));
        assert!(!wheel.apply(&mut t.slider, &t.state, invalid));
        assert_eq!(t.slider.value(), 1);
    }
    for (lines, expected) in [
        (-1.75, 0),
        (-0.75, 0),
        (0.5, 0),
        (0.5, 1),
        (f64::MAX, u32::MAX),
        (0.75, u32::MAX),
        (-0.75, u32::MAX),
        (-0.25, u32::MAX - 1),
        (1.5, u32::MAX),
        (f64::MIN, 0),
    ] {
        assert!(wheel.apply(&mut t.slider, &t.state, lines));
        assert_eq!(t.slider.value(), expected);
        if (lines < 0.0 && expected == 0) || (lines > 0.0 && expected == u32::MAX) {
            assert!(wheel.source.is_none());
        }
    }
}

#[test]
fn parent_scroll_and_scrollbar_capture_keep_their_ordinary_input_path() {
    let mut t = TestSlider::new(100, 50, Size::new(113, 48));
    let scroll = WidgetId::new(14);
    let height = |n| {
        LayoutConstraints::auto()
            .with_width(Dimension::Fill)
            .with_height(Dimension::Points(n))
    };
    let content = Widget::container(WidgetId::new(15), LayoutKind::Column)
        .with_constraints(height(144))
        .with_children(vec![t.slider.widget().with_constraints(height(24))]);
    t.tree = column::<()>(WidgetId::new(1))
        .child(
            Widget::scroll_view(scroll)
                .with_constraints(height(48))
                .with_children(vec![content]),
        )
        .build()
        .unwrap()
        .0;
    let mut wheel = SliderWheel::default();
    assert!(t.key(KeyboardInput::Tab).is_empty());
    assert!(t.mouse(Move(OVER)).is_empty());
    assert!(wheel.apply(&mut t.slider, &t.state, 0.75));
    let thumb = Point::new(111, 3);
    assert!(t.mouse(PrimaryDown(thumb)).is_empty());
    assert_eq!(t.state.scroll_dragging(), Some(scroll));
    assert_eq!(t.state.focused(), Some(ID));
    assert_eq!(t.state.hovered(), Some(ID));
    assert!(!wheel.apply(&mut t.slider, &t.state, 1.0));
    assert!(t.mouse(PrimaryUp(thumb)).is_empty());
    assert!(wheel.apply(&mut t.slider, &t.state, 0.5));
    assert_eq!(t.slider.value(), 50);
    assert_eq!(t.state.scroll_offset(scroll), 0);

    t.state.clear();
    assert!(t.mouse(Move(OVER)).is_empty());
    assert_eq!(t.state.hovered(), Some(ID));
    assert!(!wheel.apply(&mut t.slider, &t.state, -1.0));
    let layout = layout_with_input_state(&t.tree, t.size, &t.state).unwrap();
    crate::handle_scroll_input(&t.tree, &layout, &mut t.state, OVER, -8).unwrap();
    assert_eq!(t.state.scroll_offset(scroll), 8);
    assert_eq!(t.slider.value(), 50);
}
