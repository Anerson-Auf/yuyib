use super::*;
use TileRouteOutcome2d::{BudgetExhausted, Ready, Unreachable};
use yuyib_game_2d::{TileCollision2d, TileFog2d, TileVision2d};

mod preview;
mod timing;
mod via;

fn grid(size: [u32; 2]) -> TileNavGrid2d {
    let c = TileCollision2d::new(size, vec![false; (size[0] * size[1]) as usize]).unwrap();
    TileNavGrid2d::from_collision(size, &c).unwrap()
}

fn config() -> TileRouteConfig2d {
    TileRouteConfig2d {
        step: Duration::from_millis(100),
        ..Default::default()
    }
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

#[test]
fn continuous_retarget_and_cancel_do_not_skip_triggers() {
    let nav = grid([8, 3]);
    let mut r = TileRoute2d::new(&nav, [0, 1], config()).unwrap();
    assert_eq!(r.move_to(&nav, [6, 1]).unwrap().outcome, Ready(6));
    assert!(r.advance(&nav, ms(50)).unwrap().entered.is_empty());
    assert_eq!(r.position(), [1.0, 1.5]);
    assert_eq!(r.move_to(&nav, [1, 0]).unwrap().outcome, Ready(2));
    assert_eq!(r.position(), [1.0, 1.5]);
    assert_eq!(r.remaining().collect::<Vec<_>>(), [[1, 1], [1, 0]]);
    let frame = r.advance(&nav, ms(150)).unwrap();
    assert_eq!(frame.entered, [[1, 1], [1, 0]]);
    assert!(frame.arrived);
    assert_eq!(r.position(), [1.5, 0.5]);
    assert_eq!(r.destination(), None);
    assert_eq!(
        r.advance(&nav, ms(600)).unwrap(),
        TileRouteUpdate2d::default()
    );
    assert_eq!(r.move_to(&nav, [1, 0]).unwrap().outcome, Ready(0));
    r.move_to(&nav, [6, 0]).unwrap();
    r.advance(&nav, ms(180)).unwrap();
    r.cancel();
    assert_eq!(r.position(), [2.5, 0.5]);
    assert_eq!(r.remaining().len(), 0);
}

#[test]
fn bounded_catch_up_matches_small_updates_and_loses_no_substep_time() {
    let nav = grid([12, 1]);
    let mut slow = TileRoute2d::new(&nav, [0, 0], config()).unwrap();
    slow.move_to(&nav, [11, 0]).unwrap();
    slow.advance(&nav, ms(30)).unwrap();
    let mut fast = slow.clone();
    let a = slow.advance(&nav, ms(833)).unwrap();
    assert_eq!(a.entered.len(), 4);
    assert_eq!(a.dropped, ms(433));
    let mut entered = Vec::new();
    for dt in [123, 5, 205, 67] {
        entered.extend(fast.advance(&nav, ms(dt)).unwrap().entered);
    }
    assert_eq!(a.entered, entered);
    assert_eq!(slow.position(), fast.position());
    assert_eq!(slow.advance(&nav, ms(70)).unwrap().entered, [[5, 0]]);
}

#[test]
fn trigger_interrupts_catch_up_after_entry_without_crossing_a_portal() {
    let nav = grid([7, 1]);
    let mut route = TileRoute2d::new(&nav, [0, 0], config()).unwrap();
    route.move_to(&nav, [6, 0]).unwrap();
    let mut calls = Vec::new();
    let mut on_entry = |cell| {
        calls.push(cell);
        cell == [2, 0]
    };
    route
        .advance_until(&nav, ms(65), |_| true, &mut on_entry)
        .unwrap();
    let frame = route
        .advance_until(&nav, Duration::MAX, |_| true, on_entry)
        .unwrap();
    assert_eq!(calls, [[1, 0], [2, 0]]);
    assert_eq!(frame.entered, calls);
    assert!(!frame.arrived);
    assert_eq!(frame.dropped, Duration::MAX - ms(135));
    assert_eq!(route.position(), [2.5, 0.5]);
    assert_eq!(route.destination(), None);
    assert!(route.advance(&nav, ms(400)).unwrap().entered.is_empty());

    route.move_to(&nav, [3, 0]).unwrap();
    let frame = route
        .advance_until(&nav, ms(450), |_| true, |_| true)
        .unwrap();
    assert!(frame.arrived);
    assert_eq!(frame.entered, [[3, 0]]);
    assert_eq!(frame.dropped, ms(350));
}

#[test]
fn only_cells_entered_on_the_actual_detour_can_trigger_a_stop() {
    let mut nav = grid([4, 3]);
    let mut route = TileRoute2d::new(&nav, [0, 1], config()).unwrap();
    route.move_to(&nav, [3, 1]).unwrap();
    nav.set_obstacle(7, [1, 1]).unwrap();
    let frame = route
        .advance_until(&nav, ms(400), |[_, y]| y != 0, |[x, _]| x == 1)
        .unwrap();
    assert!(frame.replan.is_some());
    assert_eq!(frame.entered, [[0, 2], [1, 2]]);
    assert_eq!(frame.dropped, ms(200));
    assert_eq!(route.cell(), [1, 2]);
    assert_eq!(route.destination(), None);
    let other = grid([3, 3]);
    assert_eq!(
        route.advance_until(&other, ms(40), |_| panic!(), |_| panic!()),
        Err(TileRouteError2d::WrongGrid)
    );
}

#[test]
fn disappearing_passage_reroutes_once_or_stops_outside_the_blocker() {
    let mut nav = grid([5, 3]);
    let mut r = TileRoute2d::new(&nav, [0, 1], config()).unwrap();
    r.move_to(&nav, [4, 1]).unwrap();
    nav.set_obstacle(1, [2, 1]).unwrap();
    let frame = r.advance(&nav, ms(250)).unwrap();
    assert_eq!(frame.replan.unwrap().outcome, Ready(5));
    assert_eq!(frame.entered[0], [1, 1]);
    assert_ne!(frame.entered[1], [2, 1]);
    assert_eq!(r.remaining().len(), 4);
    assert_eq!(r.destination(), Some([4, 1]));
    let blocked = r.remaining().next().unwrap();
    nav.set_obstacle(2, blocked).unwrap();
    for y in 0..3 {
        nav.set_obstacle(10 + u64::from(y), [2, y]).unwrap();
    }
    let stopped = r.advance(&nav, Duration::ZERO).unwrap();
    assert_eq!(stopped.replan.unwrap().outcome, Unreachable);
    assert!(!stopped.arrived);
    assert_eq!(r.cell(), frame.entered[1]);
    assert_eq!(r.destination(), None);
    assert!(r.advance(&nav, ms(200)).unwrap().replan.is_none());
}

#[test]
fn restricted_paths_follow_exploration_and_respect_per_agent_rules() {
    let nav = grid([5, 3]);
    let mut f = TileFog2d::new(nav.grid(), Default::default()).unwrap();
    let cells = [[0, 1], [0, 2], [1, 2], [2, 2], [3, 2], [4, 2], [4, 1]];
    let guards = cells.map(|cell| TileVision2d { cell, radius: 0 });
    f.update(&nav, &guards).unwrap();
    let mut r = TileRoute2d::new(&nav, [0, 1], config()).unwrap();
    let known = |cell| f.is_explored(cell);
    assert_eq!(
        r.move_to_where(&nav, [2, 1], known).unwrap().outcome,
        Unreachable
    );
    assert_eq!(
        r.move_to_where(&nav, [4, 1], known).unwrap().outcome,
        Ready(6)
    );
    assert_eq!(r.remaining().collect::<Vec<_>>(), cells[1..]);
    assert_eq!(nav.find_path([0, 1], [4, 1]).unwrap().len(), 5);
    let frame = r.advance_where(&nav, ms(400), known).unwrap();
    assert_eq!(frame.entered, cells[1..5]);
    let frame = r
        .advance_where(&nav, ms(200), |cell| known(cell) && cell != [4, 2])
        .unwrap();
    assert_eq!(frame.replan.unwrap().outcome, Unreachable);
    assert!(frame.entered.is_empty());
}

#[test]
fn rejected_click_keeps_existing_goal_and_progress() {
    let mut nav = grid([8, 2]);
    nav.set_obstacle(1, [1, 1]).unwrap();
    let mut r = TileRoute2d::new(
        &nav,
        [0, 0],
        TileRouteConfig2d {
            max_nodes: 3,
            ..config()
        },
    )
    .unwrap();
    assert_eq!(r.move_to(&nav, [2, 0]).unwrap().outcome, Ready(2));
    r.advance(&nav, ms(40)).unwrap();
    let pos = r.position();
    assert_eq!(r.move_to(&nav, [1, 1]).unwrap().outcome, Unreachable);
    let plan = r.move_to(&nav, [7, 0]).unwrap();
    assert_eq!(plan.outcome, BudgetExhausted);
    assert_eq!(plan.stats.processed, 3);
    assert_eq!(r.move_to(&nav, [8, 0]), Err(TileRouteError2d::Outside));
    assert_eq!(
        r.advance(&grid([7, 2]), ms(210)),
        Err(TileRouteError2d::WrongGrid)
    );
    assert_eq!(r.position(), pos);
    assert_eq!(r.destination(), Some([2, 0]));
    assert!(r.advance(&nav, ms(160)).unwrap().arrived);
}

#[test]
fn zero_cost_and_invalid_spawn_are_rejected() {
    let mut nav = grid([3, 3]);
    for cfg in [
        TileRouteConfig2d {
            step: Duration::ZERO,
            ..config()
        },
        TileRouteConfig2d {
            max_steps: 0,
            ..config()
        },
    ] {
        assert!(matches!(
            TileRoute2d::new(&nav, [0, 0], cfg),
            Err(TileRouteError2d::InvalidTiming)
        ));
    }
    nav.set_obstacle(1, [1, 1]).unwrap();
    for at in [[1, 1], [0, 3]] {
        assert!(matches!(
            TileRoute2d::new(&nav, at, config()),
            Err(TileRouteError2d::InvalidStart)
        ));
    }
}

#[test]
fn resume_round_trip_preserves_fractional_motion_reversal_and_future_triggers() {
    let nav = grid([7, 3]);
    let mut before = TileRoute2d::new(&nav, [1, 1], config()).unwrap();
    before.move_to(&nav, [5, 1]).unwrap();
    before.advance(&nav, ms(135)).unwrap();
    before.move_to(&nav, [0, 1]).unwrap();
    let mut after = TileRoute2d::new(&nav, before.cell(), config()).unwrap();
    let steps = before.remaining().collect::<Vec<_>>();
    assert_eq!(steps, [[3, 1], [2, 1], [1, 1], [0, 1]]);
    assert_eq!(before.segment_elapsed(), ms(35));
    after
        .resume_where(&nav, &steps, before.segment_elapsed(), |_| true)
        .unwrap();
    for dt in [0, 64, 1, 120, 180] {
        assert_eq!(
            before.advance(&nav, ms(dt)).unwrap(),
            after.advance(&nav, ms(dt)).unwrap()
        );
        assert_eq!(before.position(), after.position());
        assert_eq!(before.segment_elapsed(), after.segment_elapsed());
        assert_eq!(before.destination(), after.destination());
    }
    assert_eq!(after.cell(), [0, 1]);
    assert!(after.destination().is_none());
    after.move_to(&nav, [6, 1]).unwrap();
    after
        .resume_where(&nav, &[], Duration::ZERO, |_| true)
        .unwrap();
    assert!(after.destination().is_none());
}

#[test]
fn resume_validates_every_step_and_rejects_bad_data_atomically() {
    use TileRouteResumeError2d::*;
    let mut nav = grid([4, 3]);
    let mut route = TileRoute2d::new(
        &nav,
        [0, 0],
        TileRouteConfig2d {
            max_nodes: 4,
            ..config()
        },
    )
    .unwrap();
    route.move_to(&nav, [3, 0]).unwrap();
    route.advance(&nav, ms(27)).unwrap();
    let remaining = route.remaining().collect::<Vec<_>>();
    assert_eq!(remaining.len(), 3);
    let unchanged = |r: &TileRoute2d| {
        assert_eq!(r.remaining().collect::<Vec<_>>(), remaining);
        assert_eq!(r.segment_elapsed(), ms(27));
    };
    for (steps, dt, error) in [
        (vec![], ms(1), InvalidTime),
        (vec![[1, 0]], ms(100), InvalidTime),
        (vec![[1, 0]], Duration::MAX, InvalidTime),
        (vec![[1, 0]; 5], ms(0), TooManySteps),
        (vec![[u32::MAX; 2]], ms(0), Blocked([u32::MAX; 2])),
        (vec![[1, 1]], ms(0), NonAdjacent([1, 1])),
        (vec![[0, 0]], ms(0), NonAdjacent([0, 0])),
        (vec![[1, 0], [3, 0]], ms(0), NonAdjacent([3, 0])),
        (vec![[1, 0], [1, 1], [1, 2]], ms(35), Blocked([1, 2])),
    ] {
        assert_eq!(
            route.resume_where(&nav, &steps, dt, |cell| {
                assert!(cell[0] < 4 && cell[1] < 3);
                cell != [1, 2]
            }),
            Err(error)
        );
        unchanged(&route);
    }
    assert_eq!(
        route.resume_where(&grid([4, 4]), &[], ms(0), |_| true),
        Err(WrongGrid)
    );
    assert_eq!(
        route.resume_where(&nav, &[], ms(0), |_| false),
        Err(Blocked([0, 0]))
    );
    nav.set_obstacle(17, [2, 0]).unwrap();
    assert_eq!(
        route.resume_where(&nav, &remaining, ms(0), |_| true),
        Err(Blocked([2, 0]))
    );
    unchanged(&route);
}
