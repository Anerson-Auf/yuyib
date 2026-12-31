use super::*;

fn same_trip(actual: &TileRoute2d, expected: &TileRoute2d) {
    assert_eq!(actual.cell(), expected.cell());
    assert_eq!(actual.segment_elapsed(), expected.segment_elapsed());
    assert!(actual.remaining().eq(expected.remaining()));
    assert!(actual.waypoints().eq(expected.waypoints()));
}

fn refused(
    route: &mut TileRoute2d,
    nav: &TileNavGrid2d,
    goal: [u32; 2],
    allowed: impl Fn([u32; 2]) -> bool,
    outcome: TileRouteOutcome2d,
) -> TileNavStats2d {
    let before = route.clone();
    let hint = route.preview_append_where(nav, goal, &allowed).unwrap();
    assert_eq!(hint.plan.outcome, outcome);
    assert_eq!(hint.remaining().len(), 0);
    assert_eq!(hint.remaining_duration(), None);
    assert_eq!(route.append_where(nav, goal, allowed).unwrap(), hint.plan);
    same_trip(route, &before);
    hint.plan.stats
}

#[test]
fn append_searches_only_the_new_leg_and_pop_restores_the_saved_detour() {
    let nav = grid([4, 2]);
    let mut route = TileRoute2d::new(&nav, HOME, config()).unwrap();
    let prefix = [BRIDGE, [1, 1], [2, 1], CAMP];
    route.resume_where(&nav, &prefix, ms(37), |_| true).unwrap();
    let before = route.clone();
    let goal = [3, 1];
    let calls = std::cell::Cell::new(0_usize);
    let allowed = |cell| {
        calls.set(calls.get() + 1);
        cell != PORT
    };
    let leg = nav
        .find_path_where(CAMP, goal, config().max_nodes - prefix.len(), allowed)
        .unwrap();
    let checks = calls.replace(0) + 1 + prefix.len();
    let hint = route.preview_append_where(&nav, goal, allowed).unwrap();
    assert_eq!(calls.replace(0), checks);
    assert_eq!(hint.plan.stats, leg.stats);
    assert_eq!(hint.plan.outcome, Ready(6));
    assert!(
        hint.remaining()
            .eq([BRIDGE, [1, 1], [2, 1], CAMP, [2, 1], goal])
    );
    assert_eq!(hint.remaining_duration(), Some(ms(563)));
    same_trip(&route, &before);

    assert_eq!(route.append_where(&nav, goal, allowed).unwrap(), hint.plan);
    assert_eq!(calls.get(), checks);
    assert!(route.remaining().eq(hint.remaining()));
    assert_eq!(route.position(), before.position());
    assert!(
        route
            .waypoint_arrivals()
            .eq([(CAMP, Some(ms(363))), (goal, Some(ms(563)))])
    );
    assert_eq!(route.pop_waypoint(), Some(goal));
    same_trip(&route, &before);
}

#[test]
fn earlier_crossings_of_a_later_goal_survive_append_restore_and_pop() {
    let nav = grid([4, 1]);
    let mut route = TileRoute2d::new(&nav, HOME, config()).unwrap();
    route.move_to(&nav, PORT).unwrap();
    route.advance(&nav, ms(30)).unwrap();
    route
        .move_via_where(&nav, &[HOME, CAMP, BRIDGE], |_| true)
        .unwrap();
    let before = route.clone();
    let hint = route.preview_append_where(&nav, HOME, |_| true).unwrap();
    assert_eq!(route.append_where(&nav, HOME, |_| true).unwrap(), hint.plan);
    let cells = [BRIDGE, HOME, BRIDGE, CAMP, BRIDGE, HOME];
    let goals = [HOME, CAMP, BRIDGE, HOME];
    assert!(hint.remaining().eq(cells));
    assert!(route.remaining().eq(cells));
    assert!(route.waypoints().eq(goals));
    assert_eq!(route.remaining_duration(), Some(ms(570)));
    let mut loaded = TileRoute2d::new(&nav, HOME, config()).unwrap();
    loaded
        .resume_via_where(&nav, &cells, route.segment_elapsed(), &goals, |_| true)
        .unwrap();
    same_trip(&loaded, &route);
    assert_eq!(loaded.pop_waypoint(), Some(HOME));
    same_trip(&loaded, &before);
    assert_eq!(
        loaded.append_where(&nav, HOME, |_| true).unwrap(),
        hint.plan
    );
    same_trip(&loaded, &route);
}

#[test]
fn legacy_loop_cannot_be_extended_until_the_early_visit_is_behind_us() {
    let nav = grid([4, 1]);
    let mut route = TileRoute2d::new(&nav, HOME, config()).unwrap();
    route
        .resume_where(&nav, &[BRIDGE, CAMP, BRIDGE], ms(20), |_| true)
        .unwrap();
    assert_eq!(
        refused(&mut route, &nav, PORT, |_| true, Unreachable),
        TileNavStats2d::default()
    );
    route.advance(&nav, ms(80)).unwrap();
    assert_eq!(route.cell(), BRIDGE);
    assert_eq!(
        route.append_where(&nav, PORT, |_| true).unwrap().outcome,
        Ready(4)
    );
    assert!(route.remaining().eq([CAMP, BRIDGE, CAMP, PORT]));
    assert!(route.waypoints().eq([BRIDGE, PORT]));
}

#[test]
fn closed_prefixes_skip_search_and_disconnected_extensions_preserve_the_trip() {
    let mut nav = grid([5, 2]);
    let mut route = TileRoute2d::new(&nav, HOME, config()).unwrap();
    route
        .move_via_where(&nav, &[BRIDGE, CAMP], |_| true)
        .unwrap();
    route.advance(&nav, ms(15)).unwrap();
    let goal = [4, 1];
    for closed in [HOME, BRIDGE, CAMP] {
        let stats = refused(&mut route, &nav, goal, |cell| cell != closed, Unreachable);
        assert_eq!(stats, TileNavStats2d::default());
    }
    let stats = refused(&mut route, &nav, goal, |[x, _]| x != 3, Unreachable);
    assert!(stats.processed > 0);
    nav.set_obstacle(1, BRIDGE).unwrap();
    let stats = refused(
        &mut route,
        &nav,
        goal,
        |cell| {
            assert_ne!(cell, BRIDGE);
            true
        },
        Unreachable,
    );
    assert_eq!(stats, TileNavStats2d::default());
}

#[test]
fn each_retained_step_costs_one_node_before_the_new_search() {
    let nav = grid([4, 1]);
    for max_nodes in [2, 3, 4] {
        let cfg = TileRouteConfig2d {
            max_nodes,
            ..config()
        };
        let mut route = TileRoute2d::new(&nav, HOME, cfg).unwrap();
        route
            .resume_where(&nav, &[BRIDGE, CAMP], ms(25), |_| true)
            .unwrap();
        if max_nodes < 4 {
            let stats = refused(&mut route, &nav, PORT, |_| true, BudgetExhausted);
            assert_eq!(stats.processed, max_nodes - 2);
        } else {
            let plan = route.append_where(&nav, PORT, |_| true).unwrap();
            assert_eq!(plan.outcome, Ready(3));
            assert_eq!(plan.stats.processed, 2);
            assert_eq!(route.remaining_duration(), Some(ms(275)));
        }
    }
}

#[test]
fn idle_append_is_a_single_move_and_a_duplicate_is_free_even_at_the_limit() {
    let nav = grid([2, 1]);
    let mut route = TileRoute2d::new(&nav, HOME, config()).unwrap();
    let single = route.preview(&nav, BRIDGE).unwrap();
    assert_eq!(
        route.preview_append_where(&nav, BRIDGE, |_| true).unwrap(),
        single
    );
    assert_eq!(
        route.append_where(&nav, BRIDGE, |_| true).unwrap(),
        single.plan
    );
    assert!(route.waypoints().eq([BRIDGE]));
    for i in 1..TileRoute2d::MAX_WAYPOINTS {
        let goal = [BRIDGE, HOME][i % 2];
        assert_eq!(
            route.append_where(&nav, goal, |_| true).unwrap().outcome,
            Ready(i + 1)
        );
    }
    route.advance(&nav, ms(50)).unwrap();
    let before = route.clone();
    let repeat = route
        .preview_append_where(&nav, HOME, |_| panic!())
        .unwrap();
    assert_eq!(repeat.plan.outcome, Ready(16));
    assert_eq!(repeat.plan.stats, TileNavStats2d::default());
    assert!(repeat.remaining().eq(route.remaining()));
    assert_eq!(repeat.remaining_duration(), route.remaining_duration());
    assert_eq!(
        route.append_where(&nav, HOME, |_| panic!()).unwrap(),
        repeat.plan
    );
    same_trip(&route, &before);
    assert_eq!(
        route.append_where(&nav, BRIDGE, |_| panic!()),
        Err(TileRouteError2d::Outside)
    );
    same_trip(&route, &before);
    route.pop_waypoint().unwrap();
    let before = route.clone();
    let other = grid([3, 1]);
    for (map, error) in [
        (&nav, TileRouteError2d::Outside),
        (&other, TileRouteError2d::WrongGrid),
    ] {
        assert_eq!(
            route.preview_append_where(map, CAMP, |_| panic!()),
            Err(error)
        );
        assert_eq!(route.append_where(map, CAMP, |_| panic!()), Err(error));
        same_trip(&route, &before);
    }
}
