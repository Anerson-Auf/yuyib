use std::cell::Cell;

use super::*;

#[test]
fn truncate_at_first_matches_actual_trigger_entry_during_a_partial_step() {
    let nav = grid([6, 1]);
    let mut route = TileRoute2d::new(&nav, [0, 0], config()).unwrap();
    let goal = [5, 0];
    route.move_to(&nav, goal).unwrap();
    route.advance(&nav, ms(125)).unwrap();
    let mut hint = route.preview(&nav, goal).unwrap();
    let stats = hint.plan.stats;
    let mut visits = Vec::new();
    assert!(hint.truncate_at_first(|cell| {
        visits.push(cell);
        visits.len() == 2
    }));
    assert_eq!(visits, [[2, 0], [3, 0]]);
    assert_eq!(hint.plan.stats, stats);
    assert_eq!(hint.plan.outcome, Ready(2));
    assert_eq!(hint.remaining_duration(), Some(ms(175)));
    assert_eq!(route.remaining_duration(), Some(ms(375)));

    let frame = route
        .advance_until(&nav, ms(400), |_| true, |cell| cell == [3, 0])
        .unwrap();
    assert!(!frame.arrived);
    assert_eq!(hint.remaining_duration(), Some(ms(400) - frame.dropped));
    assert_eq!(hint.into_cells(), frame.entered);
}

#[test]
fn truncate_at_first_revisits_only_the_retained_prefix_and_keeps_the_match() {
    let nav = grid([5, 1]);
    let route = TileRoute2d::new(&nav, [0, 0], config()).unwrap();
    let mut hint = route.preview(&nav, [4, 0]).unwrap();
    let stats = hint.plan.stats;
    assert!(hint.truncate_at_first(|cell| cell == [3, 0]));
    let shortened = hint.clone();
    assert!(!hint.truncate_at_first(|cell| cell == [3, 0]));
    let mut visits = Vec::new();
    assert!(!hint.truncate_at_first(|cell| {
        visits.push(cell);
        cell == [4, 0]
    }));
    assert_eq!(visits, [[1, 0], [2, 0], [3, 0]]);
    assert_eq!(hint, shortened);
    assert!(hint.truncate_at_first(|_| true));
    assert_eq!(hint.plan.stats, stats);
    assert_eq!(hint.plan.outcome, Ready(1));
    assert_eq!(hint.remaining_duration(), Some(ms(100)));
    assert_eq!(hint.into_cells(), [[1, 0]]);
}

#[test]
fn truncate_at_first_skips_empty_and_failed_previews() {
    let mut nav = grid([5, 2]);
    nav.set_obstacle(1, [0, 1]).unwrap();
    let cfg = TileRouteConfig2d {
        max_nodes: 2,
        ..config()
    };
    let route = TileRoute2d::new(&nav, [0, 0], cfg).unwrap();
    for (goal, outcome) in [
        ([0, 0], Ready(0)),
        ([0, 1], Unreachable),
        ([4, 0], BudgetExhausted),
    ] {
        let mut hint = route.preview(&nav, goal).unwrap();
        assert_eq!(hint.plan.outcome, outcome);
        let before = hint.clone();
        assert!(!hint.truncate_at_first(|_| panic!("no predicted entry")));
        assert_eq!(hint, before);
    }
}

#[test]
fn truncate_at_first_recovers_a_finite_duration_at_the_captured_progress() {
    let nav = grid([3, 1]);
    let cfg = TileRouteConfig2d {
        step: Duration::MAX,
        ..config()
    };
    let mut route = TileRoute2d::new(&nav, [0, 0], cfg).unwrap();
    route.move_to(&nav, [2, 0]).unwrap();
    route.advance(&nav, ms(25)).unwrap();
    let captured = route.segment_elapsed();
    let mut cached = route.preview(&nav, [2, 0]).unwrap();
    assert_eq!(cached.remaining_duration(), None);
    route.advance(&nav, ms(30)).unwrap();
    let mut fresh = route.preview(&nav, [2, 0]).unwrap();
    for hint in [&mut cached, &mut fresh] {
        assert!(hint.truncate_at_first(|cell| cell == [1, 0]));
        assert_eq!(hint.plan.outcome, Ready(1));
    }
    assert_eq!(cached.remaining_duration(), Some(Duration::MAX - ms(25)));
    assert_eq!(fresh.remaining_duration(), Some(Duration::MAX - ms(55)));
    let progress = route.segment_elapsed() - captured;
    assert_eq!(
        cached.remaining_duration().unwrap() - progress,
        fresh.remaining_duration().unwrap()
    );
}

#[test]
fn explored_detour_matches_one_search_and_the_installed_route() {
    let nav = grid([5, 2]);
    let cells = [[0, 0], [0, 1], [1, 1], [2, 1], [3, 1], [4, 1], [4, 0]];
    let mut fog = TileFog2d::new(nav.grid(), Default::default()).unwrap();
    fog.update(&nav, &cells.map(|cell| TileVision2d { cell, radius: 0 }))
        .unwrap();
    fog.update(&nav, &[]).unwrap();
    let checks = Cell::new(0);
    let known = |cell| {
        checks.set(checks.get() + 1);
        fog.is_explored(cell)
    };
    let goal = [4, 0];
    let mut route = TileRoute2d::new(&nav, cells[0], config()).unwrap();
    let search = nav
        .find_path_where(cells[0], goal, config().max_nodes, known)
        .unwrap();
    let one_search = checks.replace(0);
    assert!(one_search > 0);

    let hint = route.preview_where(&nav, goal, known).unwrap();
    assert_eq!(checks.replace(0), one_search);
    assert_eq!(hint.plan.stats, search.stats);
    assert_eq!(hint.plan.outcome, Ready(6));
    assert_eq!(hint.remaining().len(), 6);
    assert_eq!(hint.remaining().next_back(), Some(goal));
    assert_eq!(hint.remaining().collect::<Vec<_>>(), cells[1..]);
    assert_eq!(route.destination(), None);
    assert_eq!(route.move_to_where(&nav, goal, known).unwrap(), hint.plan);
    assert_eq!(checks.get(), one_search);
    assert!(route.remaining().eq(hint.remaining()));
    assert_eq!(hint.into_cells(), cells[1..]);
}

#[test]
fn partial_step_is_retained_even_when_reversing_or_targeting_its_endpoint() {
    let nav = grid([6, 1]);
    let mut route = TileRoute2d::new(&nav, [0, 0], config()).unwrap();
    route.move_to(&nav, [5, 0]).unwrap();
    route.advance(&nav, ms(125)).unwrap();
    let endpoint = route.preview(&nav, [2, 0]).unwrap();
    assert_eq!(endpoint.plan.outcome, Ready(1));
    assert_eq!(endpoint.remaining_duration(), Some(ms(75)));
    assert_eq!(endpoint.plan.stats.processed, 1);
    assert_eq!(endpoint.remaining().collect::<Vec<_>>(), [[2, 0]]);
    let turn = route.preview(&nav, [0, 0]).unwrap();
    assert_eq!(turn.plan.outcome, Ready(3));
    assert_eq!(turn.remaining_duration(), Some(ms(275)));
    assert_eq!(route.remaining_duration(), Some(ms(375)));
    assert_eq!(turn.plan.stats.processed, 3);
    assert_eq!(
        turn.remaining().collect::<Vec<_>>(),
        [[2, 0], [1, 0], [0, 0]]
    );
    assert_eq!(route.cell(), [1, 0]);
    assert_eq!(route.segment_elapsed(), ms(25));
    assert_eq!(route.position(), [1.75, 0.5]);
    assert_eq!(
        route.remaining().collect::<Vec<_>>(),
        [[2, 0], [3, 0], [4, 0], [5, 0]]
    );

    assert_eq!(route.move_to(&nav, [0, 0]).unwrap(), turn.plan);
    assert_eq!(route.remaining_duration(), turn.remaining_duration());
    assert!(route.remaining().eq(turn.remaining()));
    assert!(route.advance(&nav, ms(74)).unwrap().entered.is_empty());
    assert_eq!(route.advance(&nav, ms(1)).unwrap().entered, [[2, 0]]);
    assert_eq!(route.remaining_duration(), Some(ms(200)));
    assert_eq!(turn.remaining_duration(), Some(ms(275)));
    assert_eq!(turn.remaining().len(), 3);
}

#[test]
fn closing_either_end_of_a_partial_step_changes_only_the_prediction() {
    let mut nav = grid([3, 2]);
    let goal = [2, 0];
    let mut route = TileRoute2d::new(&nav, [0, 0], config()).unwrap();
    route.move_to(&nav, goal).unwrap();
    route.advance(&nav, ms(70)).unwrap();
    let direct = route.preview(&nav, goal).unwrap();
    let detour = route
        .preview_where(&nav, goal, |cell| cell != [1, 0])
        .unwrap();
    assert_eq!(detour.plan.outcome, Ready(4));
    assert_eq!(
        detour.remaining().collect::<Vec<_>>(),
        [[0, 1], [1, 1], [2, 1], [2, 0]]
    );
    let closed = route
        .preview_where(&nav, goal, |cell| cell != [0, 0])
        .unwrap();
    assert_eq!(closed.plan.outcome, Unreachable);
    assert_eq!(closed.remaining().len(), 0);

    nav.set_obstacle(1, [0, 0]).unwrap();
    assert_eq!(route.preview(&nav, goal).unwrap(), closed);
    nav.set_obstacle(1, [1, 0]).unwrap();
    assert_eq!(route.preview(&nav, goal).unwrap(), detour);
    assert_eq!(direct.remaining().collect::<Vec<_>>(), [[1, 0], [2, 0]]);
    assert!(route.remaining().eq(direct.remaining()));
    assert_eq!(route.segment_elapsed(), ms(70));

    assert_eq!(route.move_to(&nav, goal).unwrap(), detour.plan);
    assert!(route.remaining().eq(detour.remaining()));
    assert_eq!(route.segment_elapsed(), Duration::ZERO);
    assert!(route.advance(&nav, ms(99)).unwrap().entered.is_empty());
    assert_eq!(route.advance(&nav, ms(1)).unwrap().entered, [[0, 1]]);
}

#[test]
fn refusals_never_return_the_old_queue_or_disturb_motion() {
    let mut nav = grid([8, 2]);
    nav.set_obstacle(1, [1, 1]).unwrap();
    let mut route = TileRoute2d::new(
        &nav,
        [0, 0],
        TileRouteConfig2d {
            max_nodes: 3,
            ..config()
        },
    )
    .unwrap();
    route.move_to(&nav, [2, 0]).unwrap();
    route.advance(&nav, ms(40)).unwrap();
    for (goal, outcome, processed) in [([1, 1], Unreachable, 0), ([7, 0], BudgetExhausted, 3)] {
        let hint = route.preview(&nav, goal).unwrap();
        assert_eq!(hint.plan.outcome, outcome);
        assert_eq!(hint.plan.stats.processed, processed);
        assert_eq!(hint.remaining().len(), 0);
        assert_eq!(hint.remaining_duration(), None);
        assert_eq!(route.move_to(&nav, goal).unwrap(), hint.plan);
        assert_eq!(route.remaining_duration(), Some(ms(160)));
    }
    assert_eq!(route.preview(&nav, [8, 0]), Err(TileRouteError2d::Outside));
    assert_eq!(
        route.preview_where(&grid([7, 2]), [0, 0], |_| panic!("different grid")),
        Err(TileRouteError2d::WrongGrid)
    );
    assert_eq!(route.remaining().collect::<Vec<_>>(), [[1, 0], [2, 0]]);
    assert_eq!(route.segment_elapsed(), ms(40));
    assert!(route.advance(&nav, ms(160)).unwrap().arrived);
}

#[test]
fn zero_steps_is_a_success_and_clears_the_old_goal_only_on_move() {
    let nav = grid([4, 1]);
    let mut route = TileRoute2d::new(&nav, [0, 0], config()).unwrap();
    route.move_to(&nav, [3, 0]).unwrap();
    route.advance(&nav, ms(100)).unwrap();
    let hint = route.preview(&nav, [1, 0]).unwrap();
    assert_eq!(hint.plan.outcome, Ready(0));
    assert_eq!(hint.remaining_duration(), Some(Duration::ZERO));
    assert_eq!(hint.remaining().len(), 0);
    assert_eq!(route.destination(), Some([3, 0]));
    assert_eq!(route.move_to(&nav, [1, 0]).unwrap(), hint.plan);
    assert_eq!(route.destination(), None);
}

#[test]
fn equal_cost_paths_stay_stable_and_a_sealed_passage_returns_no_partial_path() {
    let mut nav = grid([5, 3]);
    nav.set_obstacle(1, [2, 1]).unwrap();
    let mut route = TileRoute2d::new(&nav, [0, 1], config()).unwrap();
    let goal = [4, 1];
    let hint = route.preview(&nav, goal).unwrap();
    assert_eq!(hint.plan.outcome, Ready(6));
    assert_eq!(route.preview_where(&nav, goal, |_| true).unwrap(), hint);
    assert_eq!(route.move_to(&nav, goal).unwrap(), hint.plan);
    assert!(route.remaining().eq(hint.remaining()));

    nav.set_obstacle(2, [2, 0]).unwrap();
    nav.set_obstacle(3, [2, 2]).unwrap();
    let sealed = route.preview(&nav, goal).unwrap();
    assert_eq!(sealed.plan.outcome, Unreachable);
    assert!(sealed.plan.stats.processed > 0);
    assert_eq!(sealed.remaining().len(), 0);
    assert_eq!(route.move_to(&nav, goal).unwrap(), sealed.plan);
    assert!(route.remaining().eq(hint.remaining()));
}

#[cfg(feature = "packed-maps")]
#[test]
fn different_registered_floor_of_the_same_size_is_rejected_before_filtering() {
    use yuyib_2d::{PixelPoint, Texture, TextureRegion, TextureSize};
    use yuyib_assets::Assets;
    use yuyib_game_2d::{TileLevel2d, TileLevels2d, TileMapComposer2d};

    let mut textures = Assets::new();
    let size = TextureSize::new(1, 1).unwrap();
    let handle = textures.insert(Texture::new(size));
    let region = TextureRegion::new(handle, size, PixelPoint::default(), size).unwrap();
    let mut levels = TileLevels2d::default();
    for id in ["west", "east"] {
        let (map, collision) = TileMapComposer2d::new([3, 1], [1.0; 2], vec![region])
            .unwrap()
            .build()
            .unwrap();
        levels
            .insert(TileLevel2d {
                id: id.into(),
                name: id.into(),
                map,
                collision,
            })
            .unwrap();
    }
    levels.activate("west").unwrap();
    let mut nav = TileNavGrid2d::from_active(&levels, Default::default()).unwrap();
    let mut route = TileRoute2d::new(&nav, [0, 0], config()).unwrap();
    route.move_to(&nav, [2, 0]).unwrap();
    route.advance(&nav, ms(50)).unwrap();
    levels.activate("east").unwrap();
    nav.sync_active(&levels).unwrap();
    assert_eq!(
        route.preview_where(&nav, [1, 0], |_| panic!("wrong floor")),
        Err(TileRouteError2d::WrongGrid)
    );
    assert_eq!(
        route.move_to(&nav, [1, 0]),
        Err(TileRouteError2d::WrongGrid)
    );
    assert_eq!(route.destination(), Some([2, 0]));
    assert_eq!(route.segment_elapsed(), ms(50));
}
