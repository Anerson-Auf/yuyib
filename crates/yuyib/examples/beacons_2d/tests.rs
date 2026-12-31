use super::*;
use model::STEP;
use terrain::{LIGHTS, START};
use yuyib::{platform::winit::keyboard::KeyCode, prelude::TileVisibility2d};

fn game() -> Game {
    Game::new(hud::viewport(hud::SIZE), UiImages::default()).unwrap()
}

fn finish(game: &mut Game) {
    let length = game.route.remaining().len();
    for _ in 0..=length {
        game.tick(STEP).unwrap();
    }
    assert!(!game.moving());
}

#[test]
fn any_order_lights_every_beacon_and_replay_starts_with_a_clean_chart() {
    check().unwrap();
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let mut game = game();
        let initial = game.fog.stats();
        assert_eq!(game.images.len(), 1);
        for i in order {
            game.command(Command::Visit(i));
            finish(&mut game);
            assert!(game.status.lit[i]);
            assert_eq!(
                game.fog.visibility(LIGHTS[i]),
                Some(TileVisibility2d::Visible)
            );
        }
        assert!(game.status.won());
        assert!(game.fog.stats().explored > initial.explored);
        game.command(Command::Replay);
        assert_eq!(game.steps, 0);
        assert_eq!(game.fog.stats(), initial);
        assert_eq!(game.status.lit, [false; 3]);
        assert_eq!(game.route.cell(), START);
        assert_eq!(game.images.len(), 1);
    }
}

#[test]
fn reaching_the_last_beacon_stops_on_its_cell_even_during_a_long_frame() {
    for batch in [1, 4] {
        let mut game = game();
        for goal in [LIGHTS[0], LIGHTS[1], [29, 21]] {
            game.travel(goal);
            finish(&mut game);
        }
        assert_eq!(game.status.lit, [true, true, false]);
        let before = game.steps;
        let before_time = game.time;
        game.travel([25, 21]);
        game.tick(Duration::ZERO).unwrap();
        game.tick(STEP * batch).unwrap();
        assert!(game.status.won());
        assert_eq!(game.route.cell(), LIGHTS[2]);
        assert_eq!(game.steps, before + 1);
        assert_eq!(game.time, before_time + STEP);
        assert_eq!(game.route.destination(), None);
    }
}

#[test]
fn batched_chart_matches_a_full_repaint_after_every_catch_up_frame() {
    let mut game = game();
    for goal in LIGHTS {
        game.travel(goal);
        let frames = game.route.remaining().len().div_ceil(4);
        for _ in 0..=frames {
            game.tick(STEP * 4).unwrap();
            let reference: Vec<_> = terrain::cells()
                .map(|p| (Point::new(p[0] as i32, p[1] as i32), game.pixel(p)))
                .collect();
            assert_eq!(
                game.images.patch_pixels_rgba8(model::CHART, &reference),
                Ok(0)
            );
        }
        assert_eq!(game.route.cell(), goal);
    }
    assert!(game.status.won());
}

#[test]
fn raising_the_bridge_preserves_a_valid_partial_step_and_replans_a_detour() {
    let mut game = game();
    let goal = [27, 14];
    let bridge = terrain::DRAWBRIDGE;
    game.travel(goal);
    game.tick(Duration::ZERO).unwrap();
    game.tick(STEP / 2).unwrap();
    let before = game.route.position();
    let shortest = game.route.remaining().len();
    assert!(game.route.remaining().any(|cell| cell == bridge));
    game.command(Command::Bridge);
    assert!(game.status.raised);
    assert_eq!(game.route.destination(), Some(goal));
    assert_eq!(game.route.position(), before);
    assert!(game.route.remaining().len() > shortest);
    assert!(game.route.remaining().all(|cell| cell != bridge));
    game.command(Command::Bridge);
    assert_eq!(game.route.remaining().len(), shortest);
    game.travel(bridge);
    finish(&mut game);
    game.command(Command::Bridge);
    assert!(!game.status.raised);
    game.travel([22, 14]);
    finish(&mut game);
    game.command(Command::Bridge);
    game.travel(START);
    finish(&mut game);
    assert_eq!(game.route.cell(), START);
}

#[test]
fn the_visible_lantern_and_the_door_pick_the_same_tile() {
    let mut game = game();
    game.command(Command::Overview);
    let size = [game.view.width(), game.view.height()];
    let camera = game.camera.camera(game.view);
    for light in LIGHTS {
        let [x, y] = terrain::center(light);
        for at in [[x, y], [x, y - 1.25]] {
            let cursor = camera.world_to_screen(at, size).unwrap();
            assert_eq!(game.pick(cursor.map(f64::from)), Some(light));
        }
    }
}

#[test]
fn repeated_orders_keep_moving_and_checkpoints_exclude_the_idle_frame_tail() {
    let mut game = game();
    let goal = [16, 14];
    game.travel(goal);
    game.travel(goal);
    game.tick(Duration::MAX).unwrap();
    assert_eq!(game.time, Duration::ZERO);
    for _ in 0..4 {
        game.travel(goal);
        game.tick(STEP / 4).unwrap();
    }
    assert_eq!(game.route.cell(), goal);
    assert_eq!(game.time, STEP);
    game.travel(START);
    game.tick(Duration::ZERO).unwrap();
    game.tick(Duration::from_millis(500)).unwrap();
    assert_eq!(game.route.cell(), START);
    assert_eq!(game.time, STEP * 2);
    let saved = game.checkpoint().unwrap();
    game.restore(&saved).unwrap();
    game.tick(Duration::MAX).unwrap();
    assert_eq!(game.time, STEP * 2);
    assert_eq!(game.steps, 2);
}

#[test]
fn invalid_clicks_do_not_cancel_movement_and_idle_time_is_not_charged() {
    let mut game = game();
    game.travel(LIGHTS[1]);
    game.tick(Duration::MAX).unwrap();
    assert_eq!(game.route.cell(), START);
    game.travel([0, 0]);
    assert_eq!(game.route.destination(), Some(LIGHTS[1]));
    let wall = terrain::cells()
        .find(|&p| game.fog.is_explored(p) && game.tiles[terrain::index(p)].solid())
        .unwrap();
    game.travel(wall);
    assert_eq!(game.route.destination(), Some(LIGHTS[1]));
    game.tick(STEP / 2).unwrap();
    let position = game.route.position();
    assert_ne!(position, terrain::center(START).map(f64::from));
    game.command(Command::Pause);
    game.tick(Duration::MAX).unwrap();
    game.travel(LIGHTS[2]);
    assert_eq!(game.route.destination(), Some(LIGHTS[1]));
    game.command(Command::Pause);
    game.tick(Duration::MAX).unwrap();
    assert_eq!(game.route.position(), position);
    game.tick(Duration::from_secs(3)).unwrap();
    assert_eq!(game.steps, 4);
    game.command(Command::Stop);
    assert!(!game.moving());
}

#[test]
fn disabled_beacon_shortcuts_cannot_replace_the_active_route() {
    let mut game = game();
    game.command(Command::Visit(0));
    finish(&mut game);
    game.command(Command::Visit(1));
    let mut input = input::Input::default();
    input.key(&mut game, None, KeyCode::Digit1, false);
    assert_eq!(game.route.destination(), Some(LIGHTS[1]));
    // Returning to a known cell explicitly remains possible.
    game.travel(LIGHTS[0]);
    assert!(!game.moving());
}

#[test]
fn repeated_input_does_not_starve_steps_and_focus_changes_arrow_semantics() {
    let mut game = game();
    let mut input = input::Input::default();
    input.key(&mut game, Some(model::MAP), KeyCode::ArrowRight, false);
    assert_eq!(game.map.cursor(), [16, 14]);
    assert!(!game.moving());
    for i in 0..5 {
        input.key(&mut game, None, KeyCode::ArrowLeft, i > 0);
        game.tick(STEP / 4).unwrap();
    }
    assert_eq!(game.route.cell(), [14, 14]);
    input.key(&mut game, None, KeyCode::Digit3, false);
    input.key(&mut game, None, KeyCode::Escape, false);
    assert!(!game.moving());
    assert!(!game.status.paused);
    input.key(&mut game, None, KeyCode::Escape, false);
    assert!(game.status.paused);
}

#[cfg(windows)]
#[path = "tests/surface.rs"]
pub(crate) mod surface;

#[path = "tests/daylight.rs"]
mod daylight;
#[path = "tests/itinerary.rs"]
mod itinerary;
#[path = "tests/preview.rs"]
mod preview;
#[path = "tests/timing.rs"]
mod timing;
#[path = "tests/visibility.rs"]
mod visibility;
#[cfg(windows)]
#[path = "tests/waypoints.rs"]
mod waypoints;
