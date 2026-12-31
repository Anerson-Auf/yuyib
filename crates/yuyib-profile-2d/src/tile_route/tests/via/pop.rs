use super::*;

#[test]
fn pop_keeps_the_saved_detour_through_the_first_ordered_visit() {
    let nav = grid([4, 2]);
    let mut route = TileRoute2d::new(&nav, HOME, config()).unwrap();
    // BRIDGE occurs before CAMP, at the end of the second leg, and again
    // on the way to PORT. The saved first leg takes a deliberate detour.
    let cells = [
        BRIDGE,
        [1, 1],
        [2, 1],
        CAMP,
        BRIDGE,
        HOME,
        BRIDGE,
        CAMP,
        PORT,
    ];
    let goals = [CAMP, BRIDGE, PORT];
    route
        .resume_via_where(&nav, &cells, ms(40), &goals, |_| true)
        .unwrap();
    let position = route.position();

    assert_eq!(route.pop_waypoint(), Some(PORT));
    assert!(route.remaining().eq(cells[..5].iter().copied()));
    assert!(route.waypoints().eq([CAMP, BRIDGE]));
    assert_eq!(route.destination(), Some(BRIDGE));
    assert!(
        route
            .waypoint_arrivals()
            .eq([(CAMP, Some(ms(360))), (BRIDGE, Some(ms(460)))])
    );
    assert_eq!(route.position(), position);

    assert_eq!(route.pop_waypoint(), Some(BRIDGE));
    assert!(route.via.is_empty());
    assert_eq!(route.pop_waypoint(), None);
    assert!(route.waypoints().eq([CAMP]));
    assert!(route.remaining().eq(cells[..4].iter().copied()));
    assert_eq!(route.segment_elapsed(), ms(40));
    assert_eq!(route.position(), position);
    let frame = route.advance(&nav, ms(400)).unwrap();
    assert_eq!(frame.entered, cells[..4]);
    assert!(frame.arrived);
    assert_eq!(frame.dropped, ms(40));
    assert_eq!(route.cell(), CAMP);
    assert_eq!(route.pop_waypoint(), None);
}

#[test]
fn pop_preserves_both_returns_to_the_current_cell_during_a_turnaround() {
    let nav = grid([4, 1]);
    let mut route = TileRoute2d::new(&nav, HOME, config()).unwrap();
    route.move_to(&nav, PORT).unwrap();
    route.advance(&nav, ms(35)).unwrap();
    let position = route.position();
    route
        .move_via_where(&nav, &[HOME, CAMP, HOME, PORT], |_| true)
        .unwrap();

    assert_eq!(route.pop_waypoint(), Some(PORT));
    assert_eq!(route.position(), position);
    assert!(route.waypoints().eq([HOME, CAMP, HOME]));
    assert!(
        route
            .remaining()
            .eq([BRIDGE, HOME, BRIDGE, CAMP, BRIDGE, HOME])
    );
    assert_eq!(route.remaining_duration(), Some(ms(565)));
    let first = route.advance(&nav, ms(165)).unwrap();
    assert_eq!(first.entered, [BRIDGE, HOME]);
    assert!(!first.arrived);
    assert!(route.waypoints().eq([CAMP, HOME]));
    let last = route.advance(&nav, ms(400)).unwrap();
    assert_eq!(last.entered, [BRIDGE, CAMP, BRIDGE, HOME]);
    assert!(last.arrived);
    assert_eq!(route.waypoints().len(), 0);
}

#[test]
fn pop_leaves_idle_and_single_goal_legacy_trips_untouched() {
    let nav = grid([3, 1]);
    let mut route = TileRoute2d::new(&nav, HOME, config()).unwrap();
    assert_eq!(route.pop_waypoint(), None);
    assert_eq!(route.destination(), None);
    let cells = [BRIDGE, CAMP, BRIDGE];
    route.resume_where(&nav, &cells, ms(30), |_| true).unwrap();
    assert_eq!(route.pop_waypoint(), None);
    assert!(route.remaining().eq(cells));
    assert!(route.waypoints().eq([BRIDGE]));
    assert_eq!(route.segment_elapsed(), ms(30));
    assert_eq!(route.remaining_duration(), Some(ms(270)));
}
