use super::*;
use terrain::{Cell, DRAWBRIDGE, cells};
use yuyib::prelude::TileRouteOutcome2d;

#[test]
fn comparing_island_routes_never_advances_or_reveals_terrain() {
    let mut game = game();
    game.travel(LIGHTS[0]);
    game.tick(Duration::ZERO).unwrap();
    game.tick(STEP / 3).unwrap();
    let before = game.checkpoint().unwrap();
    let goal = [27, 14];
    assert!(game.suggest(Some(goal)));
    let route: Vec<Cell> = game.preview_cells().collect();
    assert_eq!(route.last(), Some(&goal));
    assert!(route.iter().all(|&p| game.fog.is_explored(p)));
    assert!(route.contains(&DRAWBRIDGE));
    assert_eq!(
        game.preview_outcome(),
        Some(TileRouteOutcome2d::Ready(route.len()))
    );
    assert!(!game.suggest(Some(goal)), "unchanged input repeated A*");
    assert_eq!(game.checkpoint().unwrap(), before);
    game.tick(STEP / 3).unwrap();
    assert!(!game.suggest(Some(goal)), "fractional motion repeated A*");
    game.command(Command::Bridge);
    assert!(game.suggest(Some(goal)));
    let detour: Vec<_> = game.preview_cells().collect();
    assert!(!detour.contains(&DRAWBRIDGE));
    assert!(detour.len() > route.len());
    game.travel(goal);
    assert!(game.route.remaining().eq(detour));
    game.tick(Duration::ZERO).unwrap();
    game.tick(STEP).unwrap();
    assert!(
        game.suggest(Some(goal)),
        "a completed step invalidates the cache"
    );
    game.restore(&before).unwrap();
    assert!(game.preview_outcome().is_none());
    assert_eq!(game.preview_cells().count(), 0);
    assert_eq!(game.checkpoint().unwrap(), before);
}

#[test]
fn blocked_hidden_and_paused_targets_discard_the_overlay() {
    let mut game = game();
    game.command(Command::Bridge);
    let unknown = cells().find(|&p| !game.fog.is_explored(p)).unwrap();
    let rock = cells()
        .find(|&p| game.fog.is_explored(p) && game.tiles[terrain::index(p)].solid())
        .unwrap();
    for target in [Some(unknown), Some(rock), Some(DRAWBRIDGE), None] {
        assert!(game.suggest(Some(LIGHTS[0])));
        assert!(!game.suggest(target));
        assert!(game.preview_outcome().is_none());
        assert_eq!(game.preview_cells().count(), 0);
    }
    game.command(Command::Pause);
    assert!(!game.suggest(Some(LIGHTS[2])));
    assert!(game.preview_outcome().is_none());
    assert_eq!(game.route.destination(), None);
}

#[test]
fn the_forecast_finishes_at_the_last_light_even_for_a_more_distant_goal() {
    let mut game = game();
    for p in [LIGHTS[0], LIGHTS[1], [29, 21]] {
        game.travel(p);
        finish(&mut game);
    }
    let goal = [25, 21];
    assert!(game.suggest(Some(goal)));
    assert_eq!(game.preview_outcome(), Some(TileRouteOutcome2d::Ready(1)));
    assert_eq!(game.preview_goal(), Some(LIGHTS[2]));
    assert!(game.preview_cells().eq([LIGHTS[2]]));
    assert_eq!(game.preview_duration(), Some(STEP));
    game.travel(goal);
    finish(&mut game);
    assert_eq!(game.route.cell(), LIGHTS[2]);
    assert!(!game.suggest(Some(goal)));
    assert_eq!(game.preview_goal(), None);
}

#[test]
fn exploration_takes_the_previewed_steps_and_reveals_new_ground_until_exhausted() {
    let mut game = game();
    let mut input = input::Input::default();
    let initial = game.fog.stats().explored;
    for pass in 0..=game.tiles.len() {
        let known = game.fog.stats().explored;
        assert!(game.suggest_exploration());
        assert!(
            !game.suggest_exploration(),
            "unchanged frontier repeated BFS"
        );
        let path: Vec<_> = game.preview_cells().collect();
        assert!(path.iter().all(|&p| game.fog.is_explored(p)));
        assert_eq!(game.fog.stats().explored, known);
        input.key(&mut game, None, KeyCode::KeyE, false);
        if path.is_empty() {
            assert!(!game.moving());
            assert_eq!(game.status.message, "Всё доступное разведано");
            assert!(pass > 0 && known > initial);
            return;
        }
        assert_eq!(game.status.target, path.last().copied());
        assert!(game.route.remaining().eq(path.iter().copied()));
        game.tick(Duration::ZERO).unwrap();
        game.tick(STEP / 3).unwrap();
        let before = game.checkpoint().unwrap();
        // An accidental second press must not discard a partially walked edge.
        input.key(&mut game, None, KeyCode::KeyE, false);
        assert_eq!(game.checkpoint().unwrap(), before);
        game.command(Command::Stop);
        game.restore(&before).unwrap();
        assert!(game.route.remaining().eq(path));
        assert_eq!(game.route.segment_elapsed(), STEP / 3);
        finish(&mut game);
        assert!(game.fog.stats().explored > known || game.status.won());
        if game.status.won() {
            assert!(!game.suggest_exploration());
            return;
        }
    }
    panic!("exploration failed to terminate");
}

#[test]
fn no_frontier_is_invented_outside_the_map_or_while_paused() {
    use yuyib::prelude::TileVision2d;
    let mut game = game();
    game.command(Command::Pause);
    game.command(Command::Explore);
    assert_eq!(game.status.target, None);
    game.command(Command::Pause);
    game.fog
        .update_with(
            &[TileVision2d {
                cell: START,
                radius: 64,
            }],
            |_| false,
        )
        .unwrap();
    assert_eq!(game.fog.stats().explored, game.tiles.len());
    assert!(game.suggest_exploration());
    assert_eq!(
        game.preview_outcome(),
        Some(TileRouteOutcome2d::Unreachable)
    );
    game.command(Command::Explore);
    assert_eq!(game.status.message, "Всё доступное разведано");
    assert!(game.route.remaining().next().is_none());
}
