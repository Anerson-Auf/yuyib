use super::*;
use TileRouteResumeError2d::{Blocked, InvalidTime, NonAdjacent, TooManySteps, WrongGrid};

#[test]
fn mid_step_turnaround_round_trips_before_and_after_a_waypoint_and_a_detour() {
    let mut nav = grid([4, 2]);
    let mut live = TileRoute2d::new(&nav, HOME, config()).unwrap();
    live.move_to(&nav, PORT).unwrap();
    live.advance(&nav, ms(35)).unwrap();
    live.move_via_where(&nav, &[HOME, PORT, BRIDGE], |_| true)
        .unwrap();
    assert!(
        live.remaining()
            .eq([BRIDGE, HOME, BRIDGE, CAMP, PORT, CAMP, BRIDGE])
    );
    for (index, delta) in [65, 120, 125, 335, 100, 320, 0].into_iter().enumerate() {
        let steps = live.remaining().collect::<Vec<_>>();
        let goals = live.waypoints().collect::<Vec<_>>();
        let mut loaded = TileRoute2d::new(&nav, live.cell(), config()).unwrap();
        loaded
            .resume_via_where(&nav, &steps, live.segment_elapsed(), &goals, |_| true)
            .unwrap();
        assert!(loaded.remaining().eq(live.remaining()));
        assert!(loaded.waypoints().eq(live.waypoints()));
        assert_eq!(loaded.segment_elapsed(), live.segment_elapsed());
        if index == 2 {
            nav.set_obstacle(42, CAMP).unwrap();
        }
        let expected = live.advance(&nav, ms(delta)).unwrap();
        assert_eq!(expected.replan.is_some(), index == 2);
        assert_eq!(loaded.advance(&nav, ms(delta)).unwrap(), expected);
        assert_eq!(loaded.cell(), live.cell());
        assert_eq!(loaded.remaining_duration(), live.remaining_duration());
        assert!(loaded.waypoints().eq(live.waypoints()));
    }
    assert_eq!(live.cell(), BRIDGE);
    assert_eq!(live.destination(), None);
}

#[test]
fn strict_resume_rejects_mismatches_without_changing_the_previous_trip() {
    let nav = grid([4, 1]);
    let mut route = TileRoute2d::new(&nav, HOME, config()).unwrap();
    route
        .move_via_where(&nav, &[PORT, BRIDGE], |_| true)
        .unwrap();
    route.advance(&nav, ms(27)).unwrap();
    let baseline = route.clone();
    let cases: &[(&[_], &[_])] = &[
        (&[], &[BRIDGE]),
        (&[BRIDGE], &[]),
        (&[BRIDGE, CAMP], &[CAMP, BRIDGE]),
        (&[BRIDGE, CAMP, PORT], &[CAMP, BRIDGE, PORT]),
        (&[BRIDGE, CAMP], &[PORT, CAMP]),
        (&[BRIDGE, CAMP], &[BRIDGE]),
        (&[BRIDGE, CAMP, BRIDGE], &[BRIDGE]),
        (&[BRIDGE, CAMP, BRIDGE], &[BRIDGE, BRIDGE]),
        (&[BRIDGE, CAMP, BRIDGE, CAMP], &[BRIDGE, CAMP]),
        (&[BRIDGE, CAMP], &[BRIDGE, [u32::MAX; 2]]),
        (&[BRIDGE, BRIDGE, CAMP], &[BRIDGE, CAMP]),
        (&[BRIDGE, PORT], &[BRIDGE, PORT]),
    ];
    for &(steps, goals) in cases {
        assert!(matches!(
            route.resume_via_where(&nav, steps, ms(0), goals, |_| true),
            Err(NonAdjacent(_))
        ));
        assert!(route.remaining().eq(baseline.remaining()));
        assert!(route.waypoints().eq(baseline.waypoints()));
        assert_eq!(route.segment_elapsed(), baseline.segment_elapsed());
    }
    // The final cell may be visited earlier if other goals are still pending.
    let steps = [BRIDGE, CAMP, BRIDGE];
    route
        .resume_via_where(&nav, &steps, ms(75), &steps, |_| true)
        .unwrap();
    assert!(route.waypoints().eq(steps));
    let frame = route.advance(&nav, ms(225)).unwrap();
    assert!(frame.arrived);
    assert_eq!(frame.entered, steps);
    assert_eq!(route.waypoints().len(), 0);
}

#[test]
fn strict_resume_checks_limits_before_traversal_and_validates_every_step() {
    let nav = grid([4, 2]);
    let mut route = TileRoute2d::new(
        &nav,
        HOME,
        TileRouteConfig2d {
            max_nodes: 18,
            ..config()
        },
    )
    .unwrap();
    let steps: [_; 16] = std::array::from_fn(|i| [BRIDGE, HOME][i % 2]);
    route
        .resume_via_where(&nav, &steps, ms(90), &steps, |_| true)
        .unwrap();
    assert_eq!(
        route.resume_via_where(&nav, &[HOME; 19], ms(0), &[HOME], |_| panic!()),
        Err(TooManySteps)
    );
    assert_eq!(
        route.resume_via_where(&nav, &steps, ms(0), &[HOME; 17], |_| panic!()),
        Err(TooManySteps)
    );
    assert_eq!(
        route.resume_via_where(&grid([4, 1]), &steps, ms(0), &steps, |_| panic!()),
        Err(WrongGrid)
    );
    assert_eq!(
        route.resume_via_where(&nav, &steps, ms(100), &steps, |_| panic!()),
        Err(InvalidTime)
    );
    assert_eq!(
        route.resume_via_where(&nav, &[], ms(1), &[], |_| panic!()),
        Err(InvalidTime)
    );
    assert_eq!(
        route.resume_via_where(
            &nav,
            &[BRIDGE, CAMP, PORT],
            ms(0),
            &[BRIDGE, PORT],
            |cell| cell != CAMP
        ),
        Err(Blocked(CAMP))
    );
    assert_eq!(
        route.resume_via_where(&nav, &[[1, 1]], ms(0), &[[1, 1]], |_| true),
        Err(NonAdjacent([1, 1]))
    );
    assert_eq!(
        route.resume_via_where(&nav, &[[4, 0]], ms(0), &[[4, 0]], |cell| cell == HOME),
        Err(Blocked([4, 0]))
    );
    assert_eq!(route.segment_elapsed(), ms(90));
    assert!(route.remaining().eq(steps));
    assert!(route.waypoints().eq(steps));
    route
        .resume_via_where(&nav, &[], ms(0), &[], |_| true)
        .unwrap();
    assert_eq!(route.waypoints().len(), 0);
    assert_eq!(route.remaining_duration(), Some(ms(0)));
}

#[test]
fn ordinary_resume_still_accepts_an_earlier_visit_to_the_destination() {
    let nav = grid([3, 1]);
    let mut route = TileRoute2d::new(&nav, HOME, config()).unwrap();
    route
        .resume_via_where(&nav, &[BRIDGE, CAMP], ms(0), &[CAMP], |_| true)
        .unwrap();
    assert_eq!(route.via.capacity(), 0);
    route
        .move_via_where(&nav, &[BRIDGE, CAMP], |_| true)
        .unwrap();
    let steps = [BRIDGE, CAMP, BRIDGE];
    route.resume_where(&nav, &steps, ms(30), |_| true).unwrap();
    assert!(route.waypoints().eq([BRIDGE]));
    assert!(!route.advance(&nav, ms(70)).unwrap().arrived);
    assert!(route.waypoints().eq([BRIDGE]));
    assert!(route.advance(&nav, ms(200)).unwrap().arrived);
    assert_eq!(route.waypoints().len(), 0);
}
