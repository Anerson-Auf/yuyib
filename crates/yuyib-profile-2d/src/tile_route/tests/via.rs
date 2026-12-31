use super::*;

mod append;
mod arrivals;
mod frames;
mod pop;
mod resume;

const HOME: [u32; 2] = [0, 0];
const BRIDGE: [u32; 2] = [1, 0];
const CAMP: [u32; 2] = [2, 0];
const PORT: [u32; 2] = [3, 0];

#[test]
fn joints_are_entered_once_and_early_visits_do_not_consume_later_goals() {
    let nav = grid([4, 1]);
    let mut route = TileRoute2d::new(&nav, HOME, config()).unwrap();
    let goals = [HOME, HOME, CAMP, CAMP, BRIDGE, PORT, PORT];
    let preview = route.preview_via_where(&nav, &goals, |_| true).unwrap();
    assert_eq!(route.waypoints().len(), 0);
    assert_eq!(preview.plan.outcome, Ready(5));
    assert!(preview.remaining().eq([BRIDGE, CAMP, BRIDGE, CAMP, PORT]));
    let plan = route.move_via_where(&nav, &goals, |_| true).unwrap();
    assert_eq!(plan, preview.plan);
    assert!(route.remaining().eq(preview.remaining()));
    assert_eq!(route.destination(), Some(PORT));
    assert_eq!(route.advance(&nav, ms(100)).unwrap().entered, [BRIDGE]);
    assert!(route.waypoints().eq([CAMP, BRIDGE, PORT]));
    let frame = route.advance(&nav, ms(200)).unwrap();
    assert_eq!(frame.entered, [CAMP, BRIDGE]);
    assert!(!frame.arrived);
    assert!(route.waypoints().eq([PORT]));
    let frame = route.advance(&nav, ms(230)).unwrap();
    assert_eq!(frame.entered, [CAMP, PORT]);
    assert!(frame.arrived);
    assert_eq!(frame.dropped, ms(30));
    assert_eq!(route.waypoints().len(), 0);
}

#[test]
fn single_goals_preserve_the_normal_plan_and_need_no_waypoint_storage() {
    let nav = grid([4, 1]);
    let mut route = TileRoute2d::new(&nav, HOME, config()).unwrap();
    route.move_to(&nav, PORT).unwrap();
    assert!(route.waypoints().eq([PORT]));
    route.advance(&nav, ms(40)).unwrap();
    let hint = route.preview(&nav, HOME).unwrap();
    assert_eq!(
        route.preview_via_where(&nav, &[HOME], |_| true).unwrap(),
        hint
    );
    assert_eq!(
        route.move_via_where(&nav, &[HOME], |_| true).unwrap(),
        hint.plan
    );
    assert_eq!(route.via.capacity(), 0);
    assert!(route.waypoints().eq([HOME]));
    route.move_via_where(&nav, &[CAMP, HOME], |_| true).unwrap();
    route.move_to(&nav, PORT).unwrap();
    assert!(route.waypoints().eq([PORT]));
    route.cancel();
    assert_eq!(route.waypoints().len(), 0);
}

#[test]
fn partial_retarget_finishes_the_edge_before_returning_and_stopping() {
    let nav = grid([3, 1]);
    let mut route = TileRoute2d::new(&nav, HOME, config()).unwrap();
    route.move_to(&nav, CAMP).unwrap();
    route.advance(&nav, ms(40)).unwrap();
    let straight = route
        .preview_via_where(&nav, &[BRIDGE, BRIDGE, CAMP], |_| true)
        .unwrap();
    assert!(straight.remaining().eq([BRIDGE, CAMP]));
    assert_eq!(straight.remaining_duration(), Some(ms(160)));
    let goals = [HOME, CAMP];
    let mut hint = route.preview_via_where(&nav, &goals, |_| true).unwrap();
    assert!(hint.remaining().eq([BRIDGE, HOME, BRIDGE, CAMP]));
    assert_eq!(hint.remaining_duration(), Some(ms(360)));
    assert_eq!(
        route.move_via_where(&nav, &goals, |_| true).unwrap(),
        hint.plan
    );
    assert_eq!(route.remaining_duration(), hint.remaining_duration());
    assert!(route.waypoints().eq(goals));
    assert!(hint.truncate_at_first(|cell| cell == HOME));
    let mut visits = Vec::new();
    let frame = route
        .advance_until(
            &nav,
            ms(800),
            |_| true,
            |cell| {
                visits.push(cell);
                cell == HOME
            },
        )
        .unwrap();
    assert_eq!(visits, [BRIDGE, HOME]);
    assert_eq!(frame.entered, hint.into_cells());
    assert_eq!(frame.dropped, ms(640));
    assert!(!frame.arrived);
    assert_eq!(route.waypoints().len(), 0);
}

#[test]
fn all_legs_share_queue_pops_and_report_work_through_the_first_failure() {
    let nav = grid([3, 1]);
    let goals = [BRIDGE, BRIDGE, CAMP];
    for max_nodes in [2, 3, 4] {
        let mut route = TileRoute2d::new(
            &nav,
            HOME,
            TileRouteConfig2d {
                max_nodes,
                ..config()
            },
        )
        .unwrap();
        let first = nav
            .find_path_where(HOME, BRIDGE, max_nodes, |_| true)
            .unwrap()
            .stats;
        let second = nav
            .find_path_where(BRIDGE, CAMP, max_nodes - first.processed, |_| true)
            .unwrap()
            .stats;
        let hint = route.preview_via_where(&nav, &goals, |_| true).unwrap();
        let plan = route.move_via_where(&nav, &goals, |_| true).unwrap();
        assert_eq!(plan, hint.plan);
        assert_eq!(
            plan.stats,
            TileNavStats2d {
                processed: max_nodes,
                stale: first.stale + second.stale,
                discovered: first.discovered + second.discovered,
                peak_frontier: first.peak_frontier.max(second.peak_frontier),
            }
        );
        if max_nodes == 4 {
            assert_eq!(plan.outcome, Ready(2));
            assert!(route.waypoints().eq([BRIDGE, CAMP]));
        } else {
            assert_eq!(plan.outcome, BudgetExhausted);
            assert_eq!(hint.remaining().len(), 0);
            assert_eq!(hint.remaining_duration(), None);
            assert_eq!(route.waypoints().len(), 0);
        }
    }
}

#[test]
fn invalid_or_failed_replacement_preserves_every_pending_goal_and_progress() {
    let nav = grid([4, 1]);
    let mut route = TileRoute2d::new(
        &nav,
        HOME,
        TileRouteConfig2d {
            max_nodes: 4,
            ..config()
        },
    )
    .unwrap();
    route
        .move_via_where(&nav, &[BRIDGE, HOME], |_| true)
        .unwrap();
    route.advance(&nav, ms(70)).unwrap();
    for invalid in [&[][..], &[HOME; 17], &[HOME, [4, 0]]] {
        assert_eq!(
            route.move_via_where(&nav, invalid, |_| panic!()),
            Err(TileRouteError2d::Outside)
        );
    }
    assert_eq!(
        route.move_via_where(&grid([3, 1]), &[HOME, CAMP], |_| panic!()),
        Err(TileRouteError2d::WrongGrid)
    );
    let goals = [CAMP, HOME];
    let rule = |cell| cell != PORT;
    let failed = route.preview_via_where(&nav, &[CAMP, PORT], rule).unwrap();
    assert_eq!(failed.plan.outcome, Unreachable);
    assert_eq!(failed.plan.stats.processed, 2);
    assert_eq!(failed.remaining().len(), 0);
    assert_eq!(
        route.move_via_where(&nav, &[CAMP, PORT], rule).unwrap(),
        failed.plan
    );
    assert_eq!(
        route
            .move_via_where(&nav, &goals, |_| true)
            .unwrap()
            .outcome,
        BudgetExhausted
    );
    assert!(route.waypoints().eq([BRIDGE, HOME]));
    assert!(route.remaining().eq([BRIDGE, HOME]));
    assert_eq!(route.segment_elapsed(), ms(70));
}

#[test]
fn sixteen_alternating_stops_survive_catch_up_and_cancel() {
    let nav = grid([2, 1]);
    let mut route = TileRoute2d::new(&nav, HOME, config()).unwrap();
    let goals: [_; 16] = std::array::from_fn(|i| [BRIDGE, HOME][i % 2]);
    let plan = route.move_via_where(&nav, &goals, |_| true).unwrap();
    assert_eq!(plan.outcome, Ready(16));
    assert_eq!(plan.stats.processed, 32);
    assert!(route.waypoints().eq(goals));
    let frame = route.advance(&nav, ms(900)).unwrap();
    assert_eq!(frame.entered, goals[..4]);
    assert_eq!(frame.dropped, ms(500));
    assert!(route.waypoints().eq(goals[4..].iter().copied()));
    route.cancel();
    assert_eq!(route.waypoints().len(), 0);
}

#[test]
fn closing_the_bridge_replans_the_round_trip_under_one_frame_and_search_limit() {
    let mut nav = grid([3, 2]);
    let trip = |max_nodes| {
        let cfg = TileRouteConfig2d {
            max_nodes,
            ..config()
        };
        let mut route = TileRoute2d::new(&nav, HOME, cfg).unwrap();
        let plan = route.move_via_where(&nav, &[CAMP, HOME], |_| true).unwrap();
        assert_eq!(plan.outcome, Ready(4));
        route.advance(&nav, ms(65)).unwrap();
        route
    };
    let mut route = trip(config().max_nodes);
    let mut limited = trip(6);
    nav.set_obstacle(17, BRIDGE).unwrap();
    let frame = route.advance(&nav, ms(900)).unwrap();
    assert_eq!(frame.replan.unwrap().outcome, Ready(8));
    assert_eq!(frame.entered, [[0, 1], [1, 1], [2, 1], CAMP]);
    assert_eq!(frame.dropped, ms(500));
    assert!(!frame.arrived);
    assert!(route.waypoints().eq([HOME]));
    assert!(route.advance(&nav, ms(400)).unwrap().arrived);
    assert_eq!(route.waypoints().len(), 0);

    let stopped = limited.advance(&nav, ms(900)).unwrap();
    let replan = stopped.replan.unwrap();
    assert_eq!(replan.outcome, BudgetExhausted);
    assert_eq!(replan.stats.processed, 6);
    assert_eq!(stopped.dropped, ms(900));
    assert!(stopped.entered.is_empty());
    assert!(!stopped.arrived);
    assert_eq!(limited.waypoints().len(), 0);
    assert_eq!(limited.segment_elapsed(), Duration::ZERO);
}

#[test]
fn obstruction_after_a_joint_replans_only_unvisited_goals() {
    let mut nav = grid([4, 2]);
    let mut route = TileRoute2d::new(&nav, HOME, config()).unwrap();
    route
        .move_via_where(&nav, &[BRIDGE, PORT, HOME], |_| true)
        .unwrap();
    nav.set_obstacle(1, CAMP).unwrap();
    let frame = route.advance(&nav, ms(175)).unwrap();
    assert_eq!(frame.entered, [BRIDGE]);
    assert_eq!(frame.replan.unwrap().outcome, Ready(9));
    assert_eq!(route.segment_elapsed(), ms(75));
    assert!(route.waypoints().eq([PORT, HOME]));
    nav.set_obstacle(2, [1, 1]).unwrap();
    let frame = route
        .advance_where(&nav, ms(50), |cell| cell != PORT)
        .unwrap();
    assert_eq!(frame.replan.unwrap().outcome, Unreachable);
    assert_eq!(frame.dropped, ms(50));
    assert_eq!(route.waypoints().len(), 0);
}

#[test]
fn losing_the_held_step_satisfies_a_turnaround_without_a_second_entry() {
    let mut nav = grid([3, 2]);
    let mut route = TileRoute2d::new(&nav, HOME, config()).unwrap();
    route.move_to(&nav, CAMP).unwrap();
    route.advance(&nav, ms(80)).unwrap();
    route.move_via_where(&nav, &[HOME, CAMP], |_| true).unwrap();
    nav.set_obstacle(1, BRIDGE).unwrap();
    let frame = route
        .advance_until(&nav, ms(50), |_| true, |_| panic!())
        .unwrap();
    assert_eq!(frame.replan.unwrap().outcome, Ready(4));
    assert_eq!(route.segment_elapsed(), ms(50));
    assert!(frame.entered.is_empty());
    assert!(!frame.arrived);
    assert!(route.waypoints().eq([CAMP]));
    assert_eq!(route.remaining_duration(), Some(ms(350)));
}
