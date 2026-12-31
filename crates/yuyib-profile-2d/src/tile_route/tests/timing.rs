use super::*;

#[test]
fn remaining_duration_tracks_resumed_progress_and_ignores_dropped_time() {
    let nav = grid([7, 1]);
    let mut route = TileRoute2d::new(&nav, [0, 0], config()).unwrap();
    assert_eq!(route.remaining_duration(), Some(Duration::ZERO));
    let cells = [[1, 0], [2, 0], [3, 0], [4, 0], [5, 0], [6, 0]];
    route.resume_where(&nav, &cells, ms(25), |_| true).unwrap();
    assert_eq!(route.remaining_duration(), Some(ms(575)));

    let frame = route.advance(&nav, ms(1000)).unwrap();
    assert_eq!(frame.dropped, ms(600));
    assert_eq!(route.remaining_duration(), Some(ms(175)));
    let tick = Duration::from_nanos(1);
    assert!(!route.advance(&nav, ms(175) - tick).unwrap().arrived);
    assert_eq!(route.remaining_duration(), Some(tick));
    assert!(route.advance(&nav, tick).unwrap().arrived);
    assert_eq!(route.remaining_duration(), Some(Duration::ZERO));

    route.move_to(&nav, [0, 0]).unwrap();
    route.advance(&nav, ms(50)).unwrap();
    route.cancel();
    assert_eq!(route.remaining_duration(), Some(Duration::ZERO));
}

#[test]
fn remaining_duration_follows_automatic_detours_and_trigger_stops() {
    let mut nav = grid([3, 2]);
    let mut route = TileRoute2d::new(&nav, [0, 0], config()).unwrap();
    route.move_to(&nav, [2, 0]).unwrap();
    route.advance(&nav, ms(70)).unwrap();
    assert_eq!(route.remaining_duration(), Some(ms(130)));
    nav.set_obstacle(1, [1, 0]).unwrap();
    let detour = route.preview(&nav, [2, 0]).unwrap();
    assert_eq!(detour.remaining_duration(), Some(ms(400)));
    let frame = route.advance(&nav, ms(25)).unwrap();
    assert_eq!(frame.replan, Some(detour.plan));
    assert_eq!(route.remaining_duration(), Some(ms(375)));
    let stop = route
        .advance_until(&nav, ms(200), |_| true, |_| true)
        .unwrap();
    assert_eq!(stop.dropped, ms(125));
    assert_eq!(route.remaining_duration(), Some(Duration::ZERO));
}

#[test]
fn remaining_duration_checks_overflow_only_after_subtracting_progress() {
    let nav = grid([3, 1]);
    let tick = Duration::from_nanos(1);
    // Two full steps exceed Duration::MAX by exactly one nanosecond.
    let cfg = TileRouteConfig2d {
        step: Duration::MAX / 2 + tick,
        ..config()
    };
    let mut route = TileRoute2d::new(&nav, [0, 0], cfg).unwrap();
    let goal = [2, 0];
    let preview = route.preview(&nav, goal).unwrap();
    assert_eq!(preview.plan.outcome, Ready(2));
    assert_eq!(preview.remaining_duration(), None);
    route.move_to(&nav, goal).unwrap();
    assert_eq!(route.remaining_duration(), None);
    route.advance(&nav, tick).unwrap();
    assert_eq!(route.remaining_duration(), Some(Duration::MAX));
    assert_eq!(
        route.preview(&nav, goal).unwrap().remaining_duration(),
        Some(Duration::MAX)
    );
    route.advance(&nav, tick).unwrap();
    assert_eq!(route.remaining_duration(), Some(Duration::MAX - tick));
    let frame = route.advance(&nav, Duration::MAX).unwrap();
    assert!(frame.arrived);
    assert_eq!(frame.dropped, tick);
    assert_eq!(route.remaining_duration(), Some(Duration::ZERO));
}

#[cfg(target_pointer_width = "64")]
#[test]
fn remaining_duration_keeps_wide_step_counts_without_allocating_a_queue() {
    assert_eq!(
        motion_duration(usize::MAX, Duration::from_nanos(1), Duration::ZERO),
        Some(Duration::from_nanos(u64::MAX))
    );
    assert_eq!(
        motion_duration(usize::MAX, Duration::MAX, Duration::ZERO),
        None
    );
}

#[test]
fn arrival_drops_only_the_unused_tail_and_still_visits_the_goal() {
    let nav = grid([3, 1]);
    for delta in [ms(60), ms(135), Duration::MAX] {
        let mut route = TileRoute2d::new(&nav, [0, 0], config()).unwrap();
        route.move_to(&nav, [2, 0]).unwrap();
        let partial = route.advance(&nav, ms(140)).unwrap();
        assert_eq!(partial.entered, [[1, 0]]);
        assert_eq!(partial.dropped, Duration::ZERO);
        assert_eq!(route.segment_elapsed(), ms(40));

        let mut calls = Vec::new();
        let frame = route
            .advance_until(
                &nav,
                delta,
                |_| true,
                |cell| {
                    calls.push(cell);
                    false
                },
            )
            .unwrap();
        assert_eq!(calls, [[2, 0]]);
        assert_eq!(frame.entered, calls);
        assert!(frame.arrived);
        assert_eq!(frame.dropped, delta - ms(60));
        assert_eq!(route.segment_elapsed(), Duration::ZERO);
        assert_eq!(
            route.advance(&nav, delta).unwrap(),
            TileRouteUpdate2d::default()
        );
    }
}

#[test]
fn unreachable_replan_keeps_time_spent_reaching_the_last_open_cell() {
    let mut nav = grid([4, 1]);
    let mut route = TileRoute2d::new(&nav, [0, 0], config()).unwrap();
    route.move_to(&nav, [3, 0]).unwrap();
    route.advance(&nav, ms(35)).unwrap();
    nav.set_obstacle(1, [2, 0]).unwrap();

    let frame = route.advance(&nav, Duration::MAX).unwrap();
    assert_eq!(frame.replan.unwrap().outcome, Unreachable);
    assert_eq!(frame.entered, [[1, 0]]);
    assert!(!frame.arrived);
    assert_eq!(frame.dropped, Duration::MAX - ms(65));
    assert_eq!(route.destination(), None);
    assert_eq!(route.remaining_duration(), Some(Duration::ZERO));
}

#[test]
fn exhausted_replan_before_any_motion_drops_the_whole_frame() {
    let mut nav = grid([3, 2]);
    let cfg = TileRouteConfig2d {
        max_nodes: 3,
        ..config()
    };
    let mut route = TileRoute2d::new(&nav, [0, 0], cfg).unwrap();
    assert_eq!(route.move_to(&nav, [2, 0]).unwrap().outcome, Ready(2));
    route.advance(&nav, ms(40)).unwrap();
    nav.set_obstacle(1, [1, 0]).unwrap();

    let frame = route.advance(&nav, ms(500)).unwrap();
    assert_eq!(frame.replan.unwrap().outcome, BudgetExhausted);
    assert!(frame.entered.is_empty());
    assert!(!frame.arrived);
    assert_eq!(frame.dropped, ms(500));
    assert_eq!(route.segment_elapsed(), Duration::ZERO);
    assert_eq!(route.destination(), None);
    assert_eq!(route.remaining_duration(), Some(Duration::ZERO));
}

#[test]
fn blocked_turnaround_arrives_at_the_origin_without_replaying_entry() {
    let mut nav = grid([2, 1]);
    let mut route = TileRoute2d::new(&nav, [0, 0], config()).unwrap();
    route.move_to(&nav, [1, 0]).unwrap();
    route.advance(&nav, ms(40)).unwrap();
    assert_eq!(route.move_to(&nav, [0, 0]).unwrap().outcome, Ready(2));
    nav.set_obstacle(1, [1, 0]).unwrap();

    let frame = route
        .advance_until(&nav, Duration::MAX, |_| true, |_| panic!("no new entry"))
        .unwrap();
    assert_eq!(frame.replan.unwrap().outcome, Ready(0));
    assert!(frame.arrived);
    assert!(frame.entered.is_empty());
    assert_eq!(frame.dropped, Duration::MAX);
    assert_eq!(route.position(), [0.5, 0.5]);
    assert_eq!(route.segment_elapsed(), Duration::ZERO);
    assert_eq!(route.destination(), None);
}
