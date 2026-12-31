use super::*;
use terrain::{Cell, DRAWBRIDGE};

fn append(game: &mut Game, p: Cell) {
    game.command(Command::Append);
    assert!(game.status.appending);
    game.travel(p);
    assert!(!game.status.appending);
}

#[test]
fn the_picker_waits_without_charging_time_and_cancel_keeps_the_current_leg() {
    let mut game = game();
    game.set_automatic(true);
    game.travel(LIGHTS[0]);
    game.tick(Duration::ZERO).unwrap();
    game.tick(STEP / 2).unwrap();
    let position = game.route.position();
    let saved = game.checkpoint().unwrap();
    let hour = game.daylight.value();
    let mut keys = input::Input::default();
    keys.key(&mut game, None, KeyCode::KeyQ, false);
    assert!(game.status.appending && game.moving() && !game.travelling());
    for _ in 0..3 {
        game.tick(Duration::from_secs(30)).unwrap();
    }
    assert_eq!(game.daylight.value(), hour);
    assert_eq!(game.route.position(), position);
    assert_eq!(game.checkpoint().unwrap(), saved);
    keys.key(&mut game, None, KeyCode::Escape, false);
    game.tick(Duration::from_secs(30)).unwrap();
    assert!(game.travelling());
    assert_eq!(game.checkpoint().unwrap(), saved);
    game.tick(STEP / 2).unwrap();
    assert_eq!(game.steps, 1);
    keys.key(&mut game, None, KeyCode::Escape, false);
    assert!(!game.moving());
    assert!(game.route.waypoints().next().is_none());
}

#[test]
fn forecasts_keep_the_partial_step_and_change_with_the_pending_stops() {
    let mut game = game();
    game.travel([27, 14]);
    game.tick(Duration::ZERO).unwrap();
    game.tick(STEP / 2).unwrap();
    let position = game.route.position();
    let goal = LIGHTS[0];
    assert!(game.suggest(Some(goal)));
    let direct = game.preview_duration().unwrap();
    game.command(Command::Append);
    assert!(game.suggest(Some(goal)));
    let forecast = game.preview_cells().collect::<Vec<_>>();
    let duration = game.preview_duration().unwrap();
    assert!(duration > direct);
    assert!(!game.suggest(Some(goal)));
    game.travel(goal);
    assert_eq!(game.route.position(), position);
    assert!(game.route.remaining().eq(forecast));
    assert_eq!(game.route.remaining_duration(), Some(duration));
    let before = game.checkpoint().unwrap();
    for raised in [true, false] {
        game.command(Command::Bridge);
        assert!(game.route.waypoints().eq([[27, 14], goal]));
        assert_eq!(game.route.position(), position);
        assert_eq!(game.route.remaining().any(|p| p == DRAWBRIDGE), !raised);
    }
    assert_eq!(game.checkpoint().unwrap(), before);
    game.command(Command::Undo);
    assert!(game.route.waypoints().eq([[27, 14]]));
    assert_eq!(game.route.position(), position);
}

#[test]
fn a_failed_append_never_replaces_the_order_or_consumes_its_last_free_slot() {
    let mut game = game();
    game.command(Command::Bridge);
    game.travel(LIGHTS[0]);
    game.command(Command::Append);
    let unknown = terrain::cells()
        .find(|&p| !game.fog.is_explored(p))
        .unwrap();
    let old = game.checkpoint().unwrap();
    for goal in [unknown, DRAWBRIDGE, LIGHTS[0]] {
        assert!(!game.suggest(Some(goal)));
        game.travel(goal);
        assert!(game.status.appending);
        assert_eq!(game.checkpoint().unwrap(), old);
    }
    game.travel(LIGHTS[1]);
    append(&mut game, LIGHTS[0]);
    append(&mut game, START);
    let full = game.checkpoint().unwrap();
    game.command(Command::Append);
    assert!(!game.status.appending);
    game.shift = true;
    game.command(Command::Visit(2));
    assert!(!game.suggest(Some(LIGHTS[2])));
    assert_eq!(game.checkpoint().unwrap(), full);
    game.shift = false;
    let mut keys = input::Input::default();
    keys.key(&mut game, None, KeyCode::Backspace, false);
    assert!(game.route.waypoints().eq([LIGHTS[0], LIGHTS[1], LIGHTS[0]]));
    keys.key(&mut game, None, KeyCode::Digit3, false);
    assert!(game.route.waypoints().eq([LIGHTS[2]]));
}

#[test]
fn a_lifted_bridge_cancels_the_choice_when_the_required_stop_disappears() {
    let mut game = game();
    game.travel(DRAWBRIDGE);
    append(&mut game, LIGHTS[1]);
    game.command(Command::Append);
    game.command(Command::Bridge);
    assert!(game.status.raised);
    assert!(!game.status.appending);
    assert!(!game.moving());
    assert_eq!(game.status.target, None);
    assert_eq!(game.status.message, "Путь перекрыт");
}

#[test]
fn the_final_beacon_stops_the_whole_queue_and_its_preview() {
    let mut game = game();
    for goal in [LIGHTS[0], LIGHTS[1], [29, 21]] {
        game.travel(goal);
        finish(&mut game);
    }
    game.travel(LIGHTS[2]);
    game.command(Command::Append);
    assert!(game.suggest(Some([25, 21])));
    assert!(game.preview_cells().eq([LIGHTS[2]]));
    game.travel([25, 21]);
    let before = game.time;
    finish(&mut game);
    assert!(game.status.won());
    assert_eq!(game.time - before, STEP);
    assert_eq!(game.route.cell(), LIGHTS[2]);
    assert!(game.route.waypoints().next().is_none());
    assert_eq!(game.status.target, None);
}

#[test]
fn undo_keeps_the_saved_prefix_and_the_manual_camera() {
    let mut game = game();
    game.travel(LIGHTS[0]);
    append(&mut game, LIGHTS[1]);
    append(&mut game, LIGHTS[2]);
    game.tick(Duration::ZERO).unwrap();
    game.tick(STEP / 2).unwrap();
    let saved = game.checkpoint().unwrap();
    game.restore(&saved).unwrap();
    game.command(Command::FramePath);
    let mut path = game.route.remaining().collect::<Vec<_>>();
    let n = path.iter().position(|&p| p == LIGHTS[1]).unwrap();
    path.truncate(n + 1);
    let zoom = game.camera.zoom();
    let before = game.order_key();
    game.command(Command::Append);
    game.command(Command::Undo);
    assert_ne!(before, game.order_key());
    assert_eq!(game.route.segment_elapsed(), STEP / 2);
    assert!(game.route.remaining().eq(path));
    assert_eq!(game.status.target, Some(LIGHTS[1]));
    assert_eq!(game.map.cursor(), LIGHTS[1]);
    assert!(game.travelling() && !game.following);
    assert_eq!(game.camera.zoom(), zoom);
    let duration = game.route.remaining_duration().unwrap();
    let before = game.time;
    finish(&mut game);
    assert_eq!(game.time - before, duration);
    assert_eq!(game.status.lit, [true, true, false]);
}
