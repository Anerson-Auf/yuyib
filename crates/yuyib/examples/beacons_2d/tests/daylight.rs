use super::*;
use model::TIME;

#[test]
fn lighting_changes_neither_the_expedition_nor_its_checkpoint() {
    let mut game = game();
    game.command(Command::Visit(1));
    game.tick(STEP).unwrap();
    game.tick(STEP / 3).unwrap();
    let before = game.checkpoint().unwrap();
    let mut input = input::Input::default();
    assert_eq!(game.daylight.value(), 48);
    for expected in [74, 0, 25, 48, 74] {
        input.key(&mut game, None, KeyCode::KeyT, false);
        input.key(&mut game, None, KeyCode::KeyT, true);
        assert_eq!(game.daylight.value(), expected);
        assert_eq!(game.checkpoint().unwrap(), before);
    }
    game.command(Command::Pause);
    let cursor = game.map.cursor();
    let position = game.route.position();
    for (key, step) in [
        (KeyCode::Home, 0),
        (KeyCode::ArrowLeft, 0),
        (KeyCode::ArrowRight, 1),
        (KeyCode::ArrowUp, 2),
        (KeyCode::PageUp, 12),
        (KeyCode::End, 96),
        (KeyCode::ArrowDown, 95),
        (KeyCode::PageDown, 85),
    ] {
        input.key(&mut game, Some(TIME), key, true);
        game.tick(Duration::MAX).unwrap();
        assert_eq!(game.daylight.value(), step);
        assert_eq!(game.route.position(), position);
        assert_eq!(game.map.cursor(), cursor);
    }
    game.restore(&before).unwrap();
    assert_eq!(game.daylight.value(), 85);
    assert_eq!(game.route.position(), position);
    assert!(game.moving());
    finish(&mut game);
    for id in [0, 2] {
        game.command(Command::Visit(id));
        finish(&mut game);
    }
    assert!(game.status.won());
    game.command(Command::Replay);
    assert_eq!(game.daylight.value(), 85);
    assert_eq!(game.route.cell(), START);
}

#[test]
fn automatic_time_counts_only_motion_and_respects_the_preview_endpoint() {
    let mut game = game();
    game.daylight.set_value(95);
    game.command(Command::Automatic(true));
    let before = Duration::from_secs(23 * 3600 + 45 * 60);
    assert_eq!(game.sky_time(), before);
    game.tick(Duration::MAX).unwrap();
    game.command(Command::Visit(1));
    game.tick(Duration::MAX).unwrap();
    assert_eq!(game.sky_time(), before);
    game.tick(Duration::from_millis(100)).unwrap();
    assert_eq!(game.sky_time(), before + Duration::from_secs(360));
    let target = LIGHTS[1];
    assert!(game.suggest(Some(target)));
    let first = game.preview_duration().unwrap();
    assert_eq!(game.route.remaining_duration(), Some(first));
    let arrival = game.arrival_time(first).unwrap();
    game.tick(Duration::from_millis(15)).unwrap();
    assert!(!game.suggest(Some(target)), "one search per segment");
    let remain = first - Duration::from_millis(15);
    assert_eq!(game.preview_duration(), Some(remain));
    assert_eq!(game.arrival_time(remain), Some(arrival));
    game.command(Command::Pause);
    let at_pause = game.sky_time();
    game.tick(Duration::MAX).unwrap();
    game.command(Command::Pause);
    game.tick(Duration::MAX).unwrap();
    assert_eq!(game.sky_time(), at_pause);
    game.tick(Duration::from_millis(135)).unwrap();
    assert_eq!(game.sky_time(), Duration::ZERO);
    assert_eq!(game.daylight.value(), 0);
    finish(&mut game);
    assert_eq!(game.sky_time(), arrival);
    game.tick(Duration::MAX).unwrap();
    assert_eq!(game.sky_time(), arrival);
    game.command(Command::Automatic(false));
    assert_eq!(game.arrival_time(STEP), None);
}

#[test]
fn destination_and_early_stop_report_the_actual_travel_time() {
    let mut game = game();
    for i in [0, 1] {
        game.command(Command::Visit(i));
        finish(&mut game);
    }
    game.command(Command::Automatic(true));
    assert!(game.suggest(Some(LIGHTS[2])));
    let expected = game.preview_duration().unwrap();
    let arrival = game.arrival_time(expected).unwrap();
    game.command(Command::Visit(2));
    game.tick(Duration::ZERO).unwrap();
    game.tick(expected + Duration::from_secs(17)).unwrap();
    finish(&mut game);
    assert_eq!(game.sky_time(), arrival);
    assert!(game.status.won());
}
