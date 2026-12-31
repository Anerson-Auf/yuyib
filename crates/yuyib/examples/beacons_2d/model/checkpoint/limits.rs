use super::*;

fn make() -> Game {
    Game::new(
        RenderViewport::new(0, 0, 800, 540).unwrap(),
        UiImages::default(),
    )
    .unwrap()
}

#[test]
fn raising_the_bridge_finishes_a_turnaround_and_releases_append_for_exploration() {
    let mut game = make();
    let bank = [DRAWBRIDGE[0] - 1, DRAWBRIDGE[1]];
    game.travel(DRAWBRIDGE);
    game.tick(Duration::ZERO).unwrap();
    game.tick(STEP * 4).unwrap();
    game.tick(STEP + STEP / 2).unwrap();
    assert_eq!(game.route.cell(), bank);
    game.travel(bank);
    assert!(game.route.remaining().eq([DRAWBRIDGE, bank]));
    assert_eq!(game.route.segment_elapsed(), STEP / 2);
    game.command(Command::Append);
    assert!(game.status.appending);
    let steps = game.steps;
    let time = game.time;

    // Blocking the unfinished edge puts us back at the requested bank.
    // The replan succeeds with zero steps and no new cell entry.
    game.command(Command::Bridge);
    assert!(game.status.raised && !game.nav.is_walkable(DRAWBRIDGE));
    assert_eq!(game.route.cell(), bank);
    assert_eq!(game.route.segment_elapsed(), Duration::ZERO);
    assert_eq!(game.route.destination(), None);
    assert_eq!(game.route.waypoints().len(), 0);
    assert_eq!(game.status.target, None);
    assert_eq!((game.steps, game.time), (steps, time));
    assert!(!game.status.appending);

    game.command(Command::Explore);
    assert!(game.travelling());
    let next = game.route.remaining().next().unwrap();
    game.tick(Duration::ZERO).unwrap();
    game.tick(STEP).unwrap();
    assert_eq!(game.route.cell(), next);
    assert_eq!((game.steps, game.time), (steps + 1, time + STEP));
}

#[test]
fn step_parity_is_strict_until_saturation_then_two_moves_round_trip() {
    let mut game = make();
    let initial = game.checkpoint().unwrap();
    let mut saved = Checkpoint::decode(&initial).unwrap();
    saved.time = Duration::MAX;
    // At START an exact count must be even. Encode both cases with a
    // valid checksum and sufficient time to isolate the parity check.
    saved.steps = usize::MAX - 2;
    assert!(game.restore(&saved.encode().unwrap()).is_err());
    assert_eq!(game.checkpoint().unwrap(), initial);
    saved.steps = usize::MAX - 1;
    game.restore(&saved.encode().unwrap()).unwrap();
    assert_eq!((game.steps, game.time), (usize::MAX - 1, Duration::MAX));

    let goal = [START[0] + 2, START[1]];
    game.travel(goal);
    game.tick(Duration::ZERO).unwrap();
    game.tick(STEP).unwrap();
    assert_eq!(game.route.cell(), [START[0] + 1, START[1]]);
    assert_eq!(game.steps, usize::MAX);
    game.tick(STEP).unwrap();
    assert_eq!(game.route.cell(), goal);
    assert_eq!(game.steps, usize::MAX);
    assert_eq!(game.time, Duration::MAX);

    let saturated = game.checkpoint().unwrap();
    let mut loaded = make();
    loaded.restore(&saturated).unwrap();
    assert_eq!(loaded.route.cell(), goal);
    assert_eq!(loaded.steps, usize::MAX);
    assert_eq!(loaded.time, Duration::MAX);
    assert_eq!(loaded.checkpoint().unwrap(), saturated);
}
