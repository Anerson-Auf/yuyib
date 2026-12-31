use super::*;

#[test]
fn arrivals_count_the_held_step_and_only_ordered_visits_on_a_return_trip() {
    let nav = grid([4, 1]);
    let mut route = TileRoute2d::new(&nav, HOME, config()).unwrap();
    assert_eq!(route.waypoint_arrivals().len(), 0);
    route.move_to(&nav, PORT).unwrap();
    route.advance(&nav, ms(35)).unwrap();
    let goals = [HOME, CAMP, BRIDGE, HOME];
    route.move_via_where(&nav, &goals, |_| true).unwrap();
    // The held step and the outbound trip both cross BRIDGE before its turn.
    assert!(
        route
            .remaining()
            .eq([BRIDGE, HOME, BRIDGE, CAMP, BRIDGE, HOME])
    );
    {
        let mut arrivals = route.waypoint_arrivals();
        assert_eq!(arrivals.len(), goals.len());
        assert_eq!(arrivals.next(), Some((HOME, Some(ms(165)))));
        assert_eq!(arrivals.len(), 3);
        assert!(arrivals.eq([
            (CAMP, Some(ms(365))),
            (BRIDGE, Some(ms(465))),
            (HOME, Some(ms(565))),
        ]));
    }
    assert_eq!(
        route.waypoint_arrivals().nth(2),
        Some((BRIDGE, Some(ms(465))))
    );
    assert_eq!(
        route.waypoint_arrivals().last(),
        Some((HOME, route.remaining_duration()))
    );
    assert_eq!(
        route.advance(&nav, ms(165)).unwrap().entered,
        [BRIDGE, HOME]
    );
    assert!(route.waypoint_arrivals().eq([
        (CAMP, Some(ms(200))),
        (BRIDGE, Some(ms(300))),
        (HOME, Some(ms(400))),
    ]));
    assert!(route.advance(&nav, ms(400)).unwrap().arrived);
    assert_eq!(route.waypoint_arrivals().len(), 0);
}

#[test]
fn single_goal_arrival_uses_the_queue_tail_even_after_an_earlier_visit() {
    let nav = grid([3, 1]);
    let mut route = TileRoute2d::new(&nav, HOME, config()).unwrap();
    route.move_to(&nav, CAMP).unwrap();
    assert!(route.waypoint_arrivals().eq([(CAMP, Some(ms(200)))]));
    route
        .resume_where(&nav, &[BRIDGE, CAMP, BRIDGE], ms(30), |_| true)
        .unwrap();
    assert!(route.waypoint_arrivals().eq([(BRIDGE, Some(ms(270)))]));
    route.advance(&nav, ms(70)).unwrap();
    assert_eq!(route.cell(), BRIDGE);
    assert!(route.waypoint_arrivals().eq([(BRIDGE, Some(ms(200)))]));
    route.cancel();
    assert_eq!(route.waypoint_arrivals().len(), 0);
}

#[test]
fn overflowing_arrivals_become_representable_as_the_first_step_progresses() {
    let nav = grid([4, 1]);
    let tick = Duration::from_nanos(1);
    let step = Duration::MAX / 2 + tick;
    let cfg = TileRouteConfig2d { step, ..config() };
    let mut route = TileRoute2d::new(&nav, HOME, cfg).unwrap();
    route
        .move_via_where(&nav, &[BRIDGE, CAMP, PORT], |_| true)
        .unwrap();
    assert!(
        route
            .waypoint_arrivals()
            .eq([(BRIDGE, Some(step)), (CAMP, None), (PORT, None)])
    );
    route.advance(&nav, tick).unwrap();
    assert!(route.waypoint_arrivals().eq([
        (BRIDGE, Some(step - tick)),
        (CAMP, Some(Duration::MAX)),
        (PORT, None),
    ]));
    assert_eq!(route.remaining_duration(), None);
    route.advance(&nav, step).unwrap();
    assert!(
        route
            .waypoint_arrivals()
            .eq([(CAMP, Some(step - tick)), (PORT, Some(Duration::MAX))])
    );
    assert_eq!(route.remaining_duration(), Some(Duration::MAX));
}
