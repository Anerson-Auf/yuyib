use super::*;
use crate::{
    Dimension, KeyboardInput, LayoutConstraints, LayoutKind, Point, PointerInput, Size, UiAction,
    UiBuilder, Widget, handle_input, handle_keyboard_input, handle_scroll_input,
    layout_with_input_state,
};

const SCROLL: WidgetId = WidgetId::new(1);
const INNER: WidgetId = WidgetId::new(2);
const VIEW: Size = Size::new(80, 64);
const POINT: Point = Point::new(6, 6);
const TOTAL: Duration = Duration::from_millis(200);

fn height(pixels: u32) -> LayoutConstraints {
    LayoutConstraints::auto()
        .with_width(Dimension::Fill)
        .with_height(Dimension::Points(pixels))
}

fn tree(content: u32) -> UiTree {
    UiBuilder::new(WidgetId::new(3), LayoutKind::Column)
        .child(
            Widget::scroll_view(SCROLL)
                .with_constraints(height(64))
                .with_children(vec![
                    Widget::container(WidgetId::new(4), LayoutKind::Column)
                        .with_constraints(height(content))
                        .with_children(vec![
                            Widget::button(WidgetId::new(5), "Row").with_constraints(height(32)),
                        ]),
                ]),
        )
        .build()
        .unwrap()
}

fn enabled(limit: u32) -> UiInputState {
    let mut input = UiInputState::default();
    input.set_scroll_inertia(Some(UiScrollInertia::new(TOTAL, limit).unwrap()));
    input
}

fn wheel(tree: &UiTree, layout: &UiLayout, state: &mut UiInputState, delta: i32) {
    handle_scroll_input(tree, layout, state, POINT, delta).unwrap();
}

#[test]
fn rejects_empty_and_unbounded_policies_and_keeps_default_wheel_immediate() {
    for duration in [Duration::ZERO, Duration::MAX] {
        assert_eq!(
            UiScrollInertia::new(duration, 1),
            Err(UiScrollInertiaError::Duration(duration))
        );
    }
    for distance in [0, UiScrollInertia::MAX_DISTANCE + 1] {
        assert_eq!(
            UiScrollInertia::new(TOTAL, distance),
            Err(UiScrollInertiaError::Distance(distance))
        );
    }
    let tree = tree(1000);
    let mut state = UiInputState::default();
    let layout = layout_with_input_state(&tree, VIEW, &state).unwrap();
    wheel(&tree, &layout, &mut state, -40);
    assert_eq!(state.scroll_inertia(), None);
    assert_eq!(state.scroll_inertia_target(), None);
    assert!(
        advance_scroll(&tree, &layout, &mut state, TOTAL)
            .unwrap()
            .actions()
            .is_empty()
    );
    assert_eq!(state.scroll_offset(SCROLL), 40);
}

#[test]
fn finite_travel_is_identical_at_different_frame_rates_and_preserves_subpixels() {
    let tree = tree(1000);
    for frames in [1, 3, 6, 12, 24, 100] {
        let mut state = enabled(80);
        let layout = layout_with_input_state(&tree, VIEW, &state).unwrap();
        wheel(&tree, &layout, &mut state, -40);
        assert_eq!(state.scroll_offset(SCROLL), 40);
        let key = state.scroll_layout_fingerprint();
        assert!(
            advance_scroll(&tree, &layout, &mut state, Duration::ZERO)
                .unwrap()
                .actions()
                .is_empty()
        );
        assert_eq!(state.scroll_layout_fingerprint(), key);
        let mut last_time = Duration::ZERO;
        for i in 1..=frames {
            let time = TOTAL / 2 * i / frames;
            let old = state.scroll_offset(SCROLL);
            let result = advance_scroll(&tree, &layout, &mut state, time - last_time).unwrap();
            let new = state.scroll_offset(SCROLL);
            assert!(new >= old);
            assert_eq!(result.actions().is_empty(), old == new);
            last_time = time;
        }
        assert_eq!(state.scroll_offset(SCROLL), 70);
        assert_eq!(state.scroll_inertia_target(), Some(SCROLL));
        let end = advance_scroll(&tree, &layout, &mut state, Duration::MAX).unwrap();
        assert_eq!(end.actions(), &[UiAction::Scrolled(SCROLL)]);
        assert_eq!(state.scroll_offset(SCROLL), 80);
        assert_eq!(state.scroll_inertia_target(), None);
    }
}

#[test]
fn repeated_impulses_are_capped_and_reversal_discards_old_direction() {
    let tree = tree(1000);
    let mut state = enabled(40);
    let layout = layout_with_input_state(&tree, VIEW, &state).unwrap();
    for _ in 0..2 {
        wheel(&tree, &layout, &mut state, -30);
    }
    let mut forward = state.clone();
    advance_scroll(&tree, &layout, &mut forward, TOTAL).unwrap();
    assert_eq!(forward.scroll_offset(SCROLL), 100);
    wheel(&tree, &layout, &mut state, 10);
    assert_eq!(state.scroll_offset(SCROLL), 50);
    advance_scroll(&tree, &layout, &mut state, TOTAL).unwrap();
    assert_eq!(state.scroll_offset(SCROLL), 40);
    for (delta, edge) in [(i32::MIN, 936), (i32::MAX, 0)] {
        wheel(&tree, &layout, &mut state, delta);
        assert_eq!(state.scroll_offset(SCROLL), edge);
        assert_eq!(state.scroll_inertia_target(), None);
    }
}

#[test]
fn stops_on_input_capture_focus_loss_keyboard_and_manual_cancellation() {
    let tree = tree(1000);
    let mut initial = enabled(80);
    let layout = layout_with_input_state(&tree, VIEW, &initial).unwrap();
    handle_input(
        &tree,
        &layout,
        &mut initial,
        PointerInput::PrimaryDown(POINT),
    )
    .unwrap();
    assert!(initial.pressed().is_some());
    wheel(&tree, &layout, &mut initial, -40);
    assert_eq!(initial.pressed(), None);
    let layout = layout_with_input_state(&tree, VIEW, &initial).unwrap();
    for cancel in 0..7 {
        let mut state = initial.clone();
        assert_eq!(state.scroll_inertia_target(), Some(SCROLL));
        match cancel {
            0 => state.stop_scroll(),
            1 => state.clear(),
            2 => state.clear_pointer(),
            3 => state.set_scroll_inertia(None),
            4 => {
                handle_keyboard_input(&tree, &layout, &mut state, KeyboardInput::Tab).unwrap();
            }
            5 => {
                handle_scroll_input(&tree, &layout, &mut state, Point::new(-1, 4), -12).unwrap();
            }
            _ => {
                handle_input(
                    &tree,
                    &layout,
                    &mut state,
                    PointerInput::PrimaryDown(Point::new(78, 5)),
                )
                .unwrap();
                assert_eq!(state.scroll_dragging(), Some(SCROLL));
                wheel(&tree, &layout, &mut state, -100);
            }
        }
        assert_eq!(state.scroll_inertia_target(), None);
        advance_scroll(&tree, &layout, &mut state, TOTAL).unwrap();
        assert_eq!(state.scroll_offset(SCROLL), 40);
    }
}

#[test]
fn resized_or_removed_content_stops_before_a_stale_target_can_move() {
    let original = tree(1000);
    let mut state = enabled(80);
    let layout = layout_with_input_state(&original, VIEW, &state).unwrap();
    wheel(&original, &layout, &mut state, -40);
    let mut removed = state.clone();
    let empty = UiBuilder::new(WidgetId::new(6), LayoutKind::Column)
        .build()
        .unwrap();
    let layout = layout_with_input_state(&empty, VIEW, &removed).unwrap();
    assert!(
        advance_scroll(&empty, &layout, &mut removed, TOTAL)
            .unwrap()
            .actions()
            .is_empty()
    );
    assert_eq!(removed.scroll_inertia_target(), None);
    let smaller = tree(72);
    let layout = layout_with_input_state(&smaller, VIEW, &state).unwrap();
    assert_eq!(layout.bounds(WidgetId::new(4)).unwrap().origin.y, -8);
    advance_scroll(&smaller, &layout, &mut state, TOTAL).unwrap();
    assert_eq!(state.scroll_offset(SCROLL), 8);
    assert_eq!(state.scroll_inertia_target(), None);
}

fn nested(inner_height: u32) -> UiTree {
    nested_ids(inner_height, SCROLL, WidgetId::new(5))
}

fn nested_ids(inner_height: u32, parent: WidgetId, content: WidgetId) -> UiTree {
    let inner = Widget::scroll_view(INNER)
        .with_constraints(height(48))
        .with_children(vec![
            Widget::container(content, LayoutKind::Column).with_constraints(height(inner_height)),
        ]);
    let outer = Widget::scroll_view(parent)
        .with_constraints(height(64))
        .with_children(vec![
            Widget::container(WidgetId::new(4), LayoutKind::Column)
                .with_constraints(height(256))
                .with_children(vec![inner]),
        ]);
    UiBuilder::new(WidgetId::new(3), LayoutKind::Column)
        .child(outer)
        .build()
        .unwrap()
}

#[test]
fn nested_list_only_carries_momentum_within_the_same_content_and_parent() {
    let original = nested(256);
    for (tree, same) in [
        (nested(256), true),
        (nested_ids(256, SCROLL, WidgetId::new(50)), false),
        (nested_ids(256, WidgetId::new(10), WidgetId::new(5)), false),
    ] {
        let mut state = enabled(80);
        let layout = layout_with_input_state(&original, VIEW, &state).unwrap();
        wheel(&original, &layout, &mut state, -24);
        let layout = layout_with_input_state(&tree, VIEW, &state).unwrap();
        let mut repeated = state.clone();
        let result = advance_scroll(&tree, &layout, &mut state, TOTAL / 2).unwrap();
        assert_eq!(state.scroll_offset(INNER), if same { 42 } else { 24 });
        assert_eq!(state.scroll_inertia_target(), same.then_some(INNER));
        assert_eq!(result.actions().is_empty(), !same);
        // A new impulse before the next animation frame must also forget
        // the unused travel from a retired list.
        wheel(&tree, &layout, &mut repeated, -8);
        advance_scroll(&tree, &layout, &mut repeated, TOTAL).unwrap();
        assert_eq!(repeated.scroll_offset(INNER), if same { 64 } else { 40 });
    }
}

#[test]
fn nested_wheel_yields_at_either_edge_without_splitting_an_impulse() {
    let tree = nested(64);
    let mut state = UiInputState::default();
    for (delta, target, inner, outer) in [
        (i32::MIN, INNER, 16, 0),
        (-10, SCROLL, 16, 10),
        (i32::MAX, INNER, 0, 10),
        (5, SCROLL, 0, 5),
        (i32::MAX, SCROLL, 0, 0),
    ] {
        let layout = layout_with_input_state(&tree, VIEW, &state).unwrap();
        let response = handle_scroll_input(&tree, &layout, &mut state, POINT, delta).unwrap();
        assert_eq!(response.target(), Some(target), "delta {delta}");
        assert_eq!(response.actions(), &[UiAction::Scrolled(target)]);
        assert_eq!(state.scroll_offset(INNER), inner);
        assert_eq!(state.scroll_offset(SCROLL), outer);
    }
    let layout = layout_with_input_state(&tree, VIEW, &state).unwrap();
    for delta in [0, 1] {
        let blocked = handle_scroll_input(&tree, &layout, &mut state, POINT, delta).unwrap();
        assert_eq!(blocked.target(), Some(INNER));
        assert_eq!(blocked.actions(), &[]);
    }
}

#[test]
fn fitting_list_yields_to_its_parent_and_momentum_stays_with_the_receiver() {
    let tree = nested(48);
    let mut state = enabled(80);
    let layout = layout_with_input_state(&tree, VIEW, &state).unwrap();
    wheel(&tree, &layout, &mut state, -8);
    assert_eq!(state.scroll_inertia_target(), Some(SCROLL));
    assert_eq!(state.scroll_offset(INNER), 0);
    assert_eq!(state.scroll_offset(SCROLL), 8);
    let layout = layout_with_input_state(&tree, VIEW, &state).unwrap();
    advance_scroll(&tree, &layout, &mut state, TOTAL).unwrap();
    assert_eq!(state.scroll_offset(SCROLL), 16);
    assert_eq!(state.scroll_inertia_target(), None);
}

#[test]
fn touching_an_edge_by_inertia_never_starts_an_ancestor() {
    let tree = nested(60);
    let mut state = enabled(80);
    let layout = layout_with_input_state(&tree, VIEW, &state).unwrap();
    wheel(&tree, &layout, &mut state, -8);
    assert_eq!(state.scroll_inertia_target(), Some(INNER));
    advance_scroll(&tree, &layout, &mut state, TOTAL).unwrap();
    assert_eq!(state.scroll_offset(INNER), 12);
    assert_eq!(state.scroll_offset(SCROLL), 0);
    assert_eq!(state.scroll_inertia_target(), None);
    let layout = layout_with_input_state(&tree, VIEW, &state).unwrap();
    wheel(&tree, &layout, &mut state, -5);
    assert_eq!(state.scroll_inertia_target(), Some(SCROLL));
    wheel(&tree, &layout, &mut state, 4);
    assert_eq!(state.scroll_inertia_target(), Some(INNER));
    advance_scroll(&tree, &layout, &mut state, TOTAL).unwrap();
    assert_eq!(state.scroll_offset(INNER), 4);
    assert_eq!(state.scroll_offset(SCROLL), 5);
}

#[test]
fn stationary_scroll_view_blocks_wheel_and_thumb_capture_in_a_sibling_behind_it() {
    let panel = |id: WidgetId, content| {
        Widget::scroll_view(id)
            .with_constraints(height(48).with_absolute_position(Point::new(0, 0)))
            .with_children(vec![
                Widget::container(id.child("body"), LayoutKind::Column)
                    .with_constraints(height(content)),
            ])
    };
    let tree = UiBuilder::new(WidgetId::new(3), LayoutKind::Absolute)
        .child(panel(SCROLL, 256))
        .child(panel(INNER, 48))
        .build()
        .unwrap();
    let mut state = enabled(80);
    let layout = layout_with_input_state(&tree, VIEW, &state).unwrap();
    let reply = handle_scroll_input(&tree, &layout, &mut state, POINT, -16).unwrap();
    assert_eq!(reply.target(), Some(INNER));
    assert_eq!(reply.actions(), &[]);
    assert_eq!(state.scroll_offset(SCROLL), 0);
    assert_eq!(state.scroll_inertia_target(), None);
    let press = PointerInput::PrimaryDown(Point::new(79, 2));
    handle_input(&tree, &layout, &mut state, press).unwrap();
    assert_eq!(state.scroll_dragging(), None);
}

#[test]
fn wheel_skips_stationary_and_disabled_ancestors_in_order() {
    let panel = WidgetId::new(8);
    for enabled in [true, false] {
        let inner = Widget::scroll_view(INNER)
            .with_constraints(height(48))
            .with_children(vec![
                Widget::container(INNER.child("body"), LayoutKind::Column)
                    .with_constraints(height(48)),
            ]);
        let middle = Widget::scroll_view(panel)
            .with_enabled(enabled)
            .with_constraints(height(56))
            .with_children(vec![
                Widget::container(panel.child("body"), LayoutKind::Column)
                    .with_constraints(height(64))
                    .with_children(vec![inner]),
            ]);
        let outer = Widget::scroll_view(SCROLL)
            .with_constraints(height(64))
            .with_children(vec![
                Widget::container(SCROLL.child("body"), LayoutKind::Column)
                    .with_constraints(height(100))
                    .with_children(vec![middle]),
            ]);
        let tree = UiBuilder::new(WidgetId::new(3), LayoutKind::Column)
            .child(outer)
            .build()
            .unwrap();
        let mut state = UiInputState::default();
        let layout = layout_with_input_state(&tree, VIEW, &state).unwrap();
        let response = handle_scroll_input(&tree, &layout, &mut state, POINT, -10).unwrap();
        assert_eq!(
            response.target(),
            Some(if enabled { panel } else { SCROLL })
        );
        assert_eq!(state.scroll_offset(panel), if enabled { 8 } else { 0 });
        assert_eq!(state.scroll_offset(SCROLL), if enabled { 0 } else { 10 });
        let layout = layout_with_input_state(&tree, VIEW, &state).unwrap();
        let next = handle_scroll_input(&tree, &layout, &mut state, POINT, -2).unwrap();
        assert_eq!(next.actions(), &[UiAction::Scrolled(SCROLL)]);
        assert_eq!(state.scroll_offset(INNER), 0);
    }
}

#[test]
fn nested_thumb_capture_blocks_the_wheel_and_prefers_the_front_track() {
    let tree = nested(256);
    let mut state = enabled(80);
    let layout = layout_with_input_state(&tree, VIEW, &state).unwrap();
    let down = PointerInput::PrimaryDown(Point::new(79, 2));
    let reply = handle_input(&tree, &layout, &mut state, down).unwrap();
    assert_eq!(reply.target(), Some(INNER));
    assert_eq!(state.scroll_dragging(), Some(INNER));
    let held = state.clone();
    wheel(&tree, &layout, &mut state, -24);
    assert_eq!(state, held);
    let up = PointerInput::PrimaryUp(Point::new(79, 100));
    handle_input(&tree, &layout, &mut state, up).unwrap();
    assert_eq!(state.scroll_dragging(), None);
    assert_eq!(state.scroll_offset(INNER), 208);
    assert_eq!(state.scroll_offset(SCROLL), 0);
}

#[test]
fn nested_viewport_owns_its_impulse_until_another_target_accepts_the_wheel() {
    let tree = nested(256);
    let mut state = enabled(80);
    let layout = layout_with_input_state(&tree, VIEW, &state).unwrap();
    wheel(&tree, &layout, &mut state, -16);
    assert_eq!(state.scroll_inertia_target(), Some(INNER));
    advance_scroll(&tree, &layout, &mut state, TOTAL / 2).unwrap();
    assert_eq!(state.scroll_offset(INNER), 28);
    assert_eq!(state.scroll_offset(SCROLL), 0);
    handle_scroll_input(&tree, &layout, &mut state, Point::new(10, 55), -8).unwrap();
    assert_eq!(state.scroll_inertia_target(), Some(SCROLL));
    advance_scroll(&tree, &layout, &mut state, TOTAL).unwrap();
    assert_eq!(state.scroll_offset(INNER), 28);
    assert_eq!(state.scroll_offset(SCROLL), 16);
}

#[test]
fn explicit_reveal_stops_motion_even_when_the_requested_record_was_already_visible() {
    use crate::components::UniformList;
    use std::num::NonZeroU32;
    let mut state = enabled(80);
    let list = UniformList::new(SCROLL, 100_000, NonZeroU32::new(32).unwrap(), 64).unwrap();
    let tree = tree(3_200_000);
    let layout = layout_with_input_state(&tree, VIEW, &state).unwrap();
    wheel(&tree, &layout, &mut state, -32);
    assert!(list.reveal(&mut state, 1));
    assert_eq!(state.scroll_inertia_target(), None);
    assert_eq!(state.scroll_offset(SCROLL), 32);
}

#[test]
fn invalid_layout_is_reported_without_consuming_time_or_mutating_scroll() {
    let mut state = enabled(80);
    let tree = tree(1000);
    let layout = layout_with_input_state(&tree, VIEW, &state).unwrap();
    wheel(&tree, &layout, &mut state, -32);
    let before = state.clone();
    assert_eq!(
        handle_scroll_input(&tree, &UiLayout::default(), &mut state, POINT, -32),
        Err(UiError::UnknownLayoutWidget(tree.root().id()))
    );
    assert_eq!(state, before);
    assert_eq!(
        advance_scroll(&tree, &UiLayout::default(), &mut state, TOTAL),
        Err(UiError::UnknownLayoutWidget(SCROLL))
    );
    assert_eq!(state, before);
}
