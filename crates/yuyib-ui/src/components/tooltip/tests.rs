use super::*;
use crate::{
    Dimension, KeyboardInput, LayoutConstraints, PointerInput, UiInputState,
    components::{button, column},
    handle_input, handle_keyboard_input, layout_with_input_state,
};

const FIRST: WidgetId = WidgetId::new(1);
const SECOND: WidgetId = WidgetId::new(2);

fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
    Rect {
        origin: Point::new(x, y),
        size: Size::new(width, height),
    }
}

#[test]
fn same_target_keeps_its_deadline_and_wakes_exactly_once() {
    let mut tip = Tooltip::default();
    let start = Instant::now();
    let due = start + Duration::from_millis(500);
    let early = due - Duration::from_millis(1);
    assert_eq!(tip.remaining(start), None);
    assert!(tip.hover(Some(FIRST), start));
    assert!(!tip.hover(Some(FIRST), early));
    assert!(!tip.advance(early));
    assert_eq!(tip.visible(), None);
    assert_eq!(tip.remaining(early), Some(Duration::from_millis(1)));
    assert_eq!(tip.remaining(due), Some(Duration::ZERO));
    assert!(tip.advance(due));
    assert_eq!(tip.visible(), Some(FIRST));
    assert_eq!(tip.remaining(due), None);
    assert!(!tip.advance(due));
    assert!(!tip.hover(Some(FIRST), due));
}

#[test]
fn target_change_restarts_delay_and_ignores_the_previous_wake() {
    let delay = Duration::from_millis(300);
    let mut tip = Tooltip::new(delay);
    let start = Instant::now();
    let next = start + Duration::from_millis(200);
    tip.hover(Some(FIRST), start);
    assert!(tip.hover(Some(SECOND), next));
    assert!(!tip.advance(start + delay));
    assert_eq!(
        tip.remaining(start + delay),
        Some(Duration::from_millis(200))
    );
    let late = next + Duration::from_secs(2);
    assert!(tip.advance(late));
    assert_eq!(tip.visible(), Some(SECOND));
    assert!(tip.hover(Some(FIRST), late));
    assert_eq!(tip.visible(), None);
    assert_eq!(tip.remaining(late), Some(delay));
    assert!(tip.hover(None, late));
    assert!(!tip.advance(late + delay));
    assert_eq!(tip.target(), None);
}

#[test]
fn keyboard_focus_bypasses_delay_and_blur_cancels_both_states() {
    let mut tip = Tooltip::default();
    let now = Instant::now();
    tip.hover(Some(FIRST), now);
    assert!(tip.focus(Some(FIRST)));
    assert_eq!(tip.visible(), Some(FIRST));
    assert_eq!(tip.remaining(now), None);
    assert!(!tip.hover(Some(FIRST), now));
    assert!(tip.focus(Some(SECOND)));
    assert_eq!(tip.visible(), Some(SECOND));
    assert!(tip.focus(None));
    assert_eq!(tip.visible(), None);
    tip.hover(Some(SECOND), now);
    assert!(tip.clear());
    assert!(!tip.advance(now + Duration::from_secs(1)));
    assert_eq!(tip.remaining(now), None);
    assert!(!tip.clear());
}

#[test]
fn escape_suppresses_pending_and_visible_targets_across_modalities() {
    let mut tip = Tooltip::default();
    let start = Instant::now();
    let later = start + Duration::from_secs(10);
    tip.hover(Some(FIRST), start);
    assert!(tip.dismiss());
    assert!(!tip.advance(later));
    assert_eq!(tip.remaining(later), None);
    assert!(!tip.focus(Some(FIRST)));
    assert!(!tip.hover(Some(FIRST), later));
    assert_eq!(tip.target(), Some(FIRST));
    assert_eq!(tip.visible(), None);

    assert!(tip.focus(Some(SECOND)));
    assert!(tip.dismiss());
    assert!(!tip.dismiss());
    assert!(!tip.hover(Some(SECOND), later));
    assert!(!tip.focus(Some(SECOND)));
    assert_eq!(tip.visible(), None);
    assert!(tip.hover(None, later));
    assert!(tip.hover(Some(SECOND), later));
    assert!(tip.advance(later + Duration::from_secs(1)));
    assert_eq!(tip.visible(), Some(SECOND));
}

#[test]
fn zero_and_extreme_delays_need_no_instant_addition() {
    let mut tip = Tooltip::new(Duration::ZERO);
    let now = Instant::now();
    assert!(tip.hover(Some(FIRST), now));
    assert_eq!(tip.visible(), Some(FIRST));
    assert_eq!(tip.remaining(now), None);
    assert!(tip.hover(None, now));
    assert_eq!(tip.visible(), None);

    let mut slow = Tooltip::new(Duration::MAX);
    slow.hover(Some(FIRST), now + Duration::from_secs(1));
    assert_eq!(slow.remaining(now), Some(Duration::MAX));
    assert!(!slow.advance(now));
}

#[test]
fn paint_bounds_do_not_intercept_clicks_or_change_tab_order() {
    let row = LayoutConstraints::auto()
        .with_width(Dimension::Fill)
        .with_height(Dimension::Points(32));
    let (tree, actions) = column(WidgetId::new(0))
        .child(button(FIRST, "First", FIRST).with_constraints(row))
        .child(button(SECOND, "Second", SECOND).with_constraints(row))
        .build()
        .unwrap();
    let mut input = UiInputState::default();
    let viewport = Size::new(160, 128);
    let layout = layout_with_input_state(&tree, viewport, &input).unwrap();
    let mut tip = Tooltip::default();
    handle_keyboard_input(&tree, &layout, &mut input, KeyboardInput::Tab).unwrap();
    tip.focus(input.focused());
    assert_eq!(tip.visible(), Some(FIRST));
    let anchor = layout.visible_bounds(FIRST).unwrap();
    let overlay = TooltipPlacement::default()
        .place(anchor, Size::new(64, 22), viewport)
        .unwrap();
    let hit = overlay.origin;
    assert!(layout.visible_bounds(SECOND).unwrap().contains(hit));
    let down = handle_input(&tree, &layout, &mut input, PointerInput::PrimaryDown(hit)).unwrap();
    assert_eq!(down.target(), Some(SECOND));
    let up = handle_input(&tree, &layout, &mut input, PointerInput::PrimaryUp(hit)).unwrap();
    assert_eq!(actions.resolve(&up), Some(SECOND));
    tip.hover(input.hovered(), Instant::now());
    assert_eq!(tip.visible(), None);
    assert_eq!(tip.target(), Some(SECOND));
    handle_keyboard_input(&tree, &layout, &mut input, KeyboardInput::Tab).unwrap();
    tip.focus(input.focused());
    assert_eq!(tip.visible(), Some(FIRST));
}

#[test]
fn prefers_below_then_flips_and_centres_on_visible_anchor() {
    let policy = TooltipPlacement::default();
    let viewport = Size::new(200, 120);
    let place = |anchor| policy.place(anchor, Size::new(64, 24), viewport);
    assert_eq!(place(rect(90, 40, 20, 16)), Some(rect(68, 60, 64, 24)));
    assert_eq!(place(rect(184, 92, 16, 24)), Some(rect(128, 64, 64, 24)));
    assert_eq!(place(rect(-10, 12, 30, 20)), Some(rect(8, 36, 64, 24)));
    assert_eq!(place(rect(60, -8, 20, 12)), Some(rect(38, 8, 64, 24)));
}

#[test]
fn short_viewports_allow_side_placement_then_a_smaller_gap() {
    let policy = TooltipPlacement::default();
    let viewport = Size::new(200, 64);
    let place = |x| policy.place(rect(x, 24, 16, 16), Size::new(64, 24), viewport);
    assert_eq!(place(28), Some(rect(48, 20, 64, 24)));
    assert_eq!(place(152), Some(rect(84, 20, 64, 24)));
    assert_eq!(
        policy.place(rect(38, 27, 20, 8), Size::new(64, 20), Size::new(96, 64)),
        Some(rect(16, 36, 64, 20))
    );
}

#[test]
fn unavoidable_overlap_favours_the_less_obscured_side() {
    // Both horizontal placements cover the whole anchor. Below hides 12 rows
    // of the anchor and above hides only 6.
    let bounds = TooltipPlacement::default().place(
        rect(38, 26, 20, 18),
        Size::new(64, 24),
        Size::new(96, 64),
    );
    assert_eq!(bounds, Some(rect(16, 8, 64, 24)));
}

#[test]
fn narrow_viewport_reserves_asymmetric_margins_before_clipping() {
    let policy = TooltipPlacement {
        margin: Insets {
            left: 7,
            top: 3,
            right: 5,
            bottom: 9,
        },
        gap: 6,
    };
    let viewport = Size::new(32, 31);
    let anchor = rect(10, 15, 2, 4);
    let desired = Size::new(u32::MAX, u32::MAX);
    assert_eq!(policy.max_size(viewport), Size::new(20, 19));
    assert_eq!(
        policy.place(anchor, desired, viewport),
        Some(rect(7, 3, 20, 19))
    );
    assert_eq!(policy.place(anchor, desired, Size::new(12, 31)), None);
    assert_eq!(policy.place(anchor, desired, Size::new(32, 12)), None);
}

#[test]
fn fractional_dpi_uses_logical_edges_until_the_paint_pass() {
    let policy = TooltipPlacement::default();
    // A 401 x 251 physical target at 125% and 150%. As in UiScale, include
    // the partial last logical unit and round the two painted edges separately.
    for (num, den) in [(5_u32, 4_u32), (3, 2)] {
        let viewport = Size::new((401 * den).div_ceil(num), (251 * den).div_ceil(num));
        let right = i32::try_from(viewport.width).unwrap();
        let bottom = i32::try_from(viewport.height).unwrap();
        let anchor = rect(right - 23, bottom - 21, 28, 24);
        let bounds = policy.place(anchor, Size::new(101, 29), viewport).unwrap();
        assert_eq!(bounds, rect(right - 109, bottom - 54, 101, 29));
        let edge = |v: u32| (v * num + den / 2) / den;
        let x = u32::try_from(bounds.origin.x).unwrap();
        let y = u32::try_from(bounds.origin.y).unwrap();
        assert!(edge(x) >= 8 && edge(x + bounds.size.width) <= 401 - 8);
        assert!(edge(y) >= 8 && edge(y + bounds.size.height) <= 251 - 8);
    }
}

#[test]
fn invalid_and_extreme_coordinates_never_wrap() {
    let viewport = Size::new(100, 80);
    let size = Size::new(24, 12);
    let policy = TooltipPlacement::default();
    for anchor in [
        rect(-10, 0, 10, 10),
        rect(100, 0, 1, 1),
        rect(5, 5, 0, 1),
        rect(0, i32::MAX, 1, u32::MAX),
    ] {
        assert_eq!(policy.place(anchor, size, viewport), None);
    }
    let full = rect(i32::MIN, i32::MIN, u32::MAX, u32::MAX);
    assert_eq!(policy.place(full, Size::new(0, 10), viewport), None);
    assert_eq!(policy.place(full, size, Size::default()), None);
    assert_eq!(policy.place(full, size, Size::new(u32::MAX, 80)), None);
    let huge = TooltipPlacement {
        margin: Insets::all(u32::MAX),
        gap: u32::MAX,
    };
    assert_eq!(huge.place(full, size, viewport), None);
    let extreme = TooltipPlacement {
        margin: Insets::all(0),
        ..huge
    };
    let limit = i32::MAX as u32;
    let viewport = Size::new(limit, limit);
    assert_eq!(
        extreme.place(full, viewport, viewport),
        Some(rect(0, 0, limit, limit))
    );
}
