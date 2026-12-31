use super::*;

fn fresh() -> Game {
    Game::new(
        RenderViewport::new(0, 0, 800, 540).unwrap(),
        UiImages::default(),
    )
    .unwrap()
}

fn reload(bytes: &[u8]) -> Game {
    let mut game = fresh();
    game.restore(bytes).unwrap();
    assert_eq!(game.checkpoint().unwrap(), bytes);
    game
}

#[test]
fn saved_detour_survives_append_and_undo_until_a_normal_retarget() {
    // Walk clockwise around START. The new goal is just one step from
    // either the end of the detour or the end of the in-flight edge.
    let [x, y] = START;
    let east = [x + 1, y];
    let north = [x, y - 1];
    let goal = [x + 1, y - 1];
    let extended = [
        east,
        [x + 1, y + 1],
        [x, y + 1],
        [x - 1, y + 1],
        [x - 1, y],
        [x - 1, y - 1],
        north,
        goal,
    ];
    let detour = &extended[..7];
    let half = STEP / 2;
    let mut original = fresh();
    original
        .route
        .resume_where(&original.nav, detour, Duration::ZERO, |p| {
            original.fog.is_explored(p)
        })
        .unwrap();
    original.tick(half).unwrap();
    let v1 = original.checkpoint().unwrap();
    assert!(v1.starts_with(HEADER_V1));
    let mut game = reload(&v1);
    assert!(game.route.remaining().eq(detour.iter().copied()));
    assert_eq!(game.route.segment_elapsed(), half);

    game.command(Command::Append);
    assert!(game.suggest(Some(goal)));
    assert!(game.preview_cells().eq(extended));
    let eta = game.preview_duration();
    assert_eq!(eta, Some(STEP * 8 - half));
    assert_eq!(game.checkpoint().unwrap(), v1);
    game.travel(goal);
    assert!(game.route.remaining().eq(extended));
    assert!(game.route.waypoints().eq([north, goal]));
    assert_eq!(game.route.remaining_duration(), eta);
    assert_eq!(game.route.segment_elapsed(), half);
    assert_eq!(game.time, half);

    let v2 = game.checkpoint().unwrap();
    assert!(v2.starts_with(HEADER_V2));
    let mut restored = reload(&v2);
    restored.command(Command::Undo);
    assert!(restored.route.remaining().eq(detour.iter().copied()));
    assert!(restored.route.waypoints().eq([north]));
    assert_eq!(restored.route.segment_elapsed(), half);
    assert_eq!(restored.route.remaining_duration(), Some(STEP * 7 - half));
    assert_eq!(restored.checkpoint().unwrap(), v1);

    assert!(restored.suggest(Some(goal)));
    assert!(restored.preview_cells().eq([east, goal]));
    assert_eq!(restored.preview_duration(), Some(STEP * 2 - half));
    restored.travel(goal);
    assert!(restored.route.remaining().eq([east, goal]));
    assert!(restored.route.waypoints().eq([goal]));
    assert_eq!(restored.route.remaining_duration(), Some(STEP * 2 - half));
}
