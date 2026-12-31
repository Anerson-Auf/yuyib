use super::*;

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
