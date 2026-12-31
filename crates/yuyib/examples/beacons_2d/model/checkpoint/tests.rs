use super::*;

fn make() -> Game {
    Game::new(
        RenderViewport::new(0, 0, 800, 540).unwrap(),
        UiImages::default(),
    )
    .unwrap()
}

fn finish(game: &mut Game) {
    let remaining = game.route.remaining().len();
    for _ in 0..=remaining {
        game.tick(STEP).unwrap();
    }
    assert!(game.route.destination().is_none());
}

fn assert_chart(game: &Game, reference: &Game) {
    let patch: Vec<_> = cells()
        .map(|p| {
            assert_eq!(game.fog.visibility(p), reference.fog.visibility(p), "{p:?}");
            (Point::new(p[0] as i32, p[1] as i32), reference.pixel(p))
        })
        .collect();
    assert_eq!(game.images.patch_pixels_rgba8(CHART, &patch), Ok(0));
}

#[test]
fn new_session_restores_detour_visible_memory_and_every_fractional_step() {
    let mut original = make();
    original.command(Command::Visit(0));
    finish(&mut original);
    original.command(Command::Bridge);
    original.command(Command::Visit(2));
    original.tick(Duration::ZERO).unwrap();
    original.tick(STEP * 3 + STEP / 2).unwrap();
    assert!(original.moving());
    let saved = original.checkpoint().unwrap();
    let mut loaded = make();
    loaded.resize(RenderViewport::new(0, 0, 312, 420).unwrap());
    loaded.restore(&saved).unwrap();
    assert_eq!(loaded.view.width(), 312);
    assert_eq!(loaded.route.position(), original.route.position());
    assert_eq!(loaded.route.segment_elapsed(), STEP / 2);
    assert_eq!(loaded.status.lit, [true, false, false]);
    assert!(loaded.status.raised && !loaded.nav.is_walkable(DRAWBRIDGE));
    assert_eq!(loaded.fog.stats().discovered, 0);
    // A checkpoint stores exploration, not transient presentation weights.
    // Compare the loaded chart with the exact settled original while the
    // route still has the same fractional step.
    assert!(original.fade.is_active() && loaded.fade.is_empty());
    original.advance_transitions(original.fade.remaining());
    original.flush_chart().unwrap();
    assert_eq!(original.checkpoint().unwrap(), saved);
    assert_chart(&loaded, &original);
    loaded.tick(Duration::MAX).unwrap();
    assert_eq!(loaded.checkpoint().unwrap(), saved);
    let remaining = original.route.remaining().len();
    for _ in 0..=remaining {
        for game in [&mut original, &mut loaded] {
            game.tick(STEP).unwrap();
        }
        assert_eq!(original.checkpoint().unwrap(), loaded.checkpoint().unwrap());
        assert_chart(&loaded, &original);
    }
    assert_eq!(loaded.status.lit, [true, false, true]);
}

#[test]
fn paused_and_completed_expeditions_do_not_replay_beacons_or_move() {
    let mut game = make();
    game.command(Command::Visit(0));
    game.tick(Duration::ZERO).unwrap();
    game.tick(STEP / 2).unwrap();
    game.command(Command::Pause);
    let paused = game.checkpoint().unwrap();
    game.command(Command::Pause);
    finish(&mut game);
    game.restore(&paused).unwrap();
    assert!(game.status.paused);
    game.tick(STEP * 3).unwrap();
    assert_eq!(game.checkpoint().unwrap(), paused);
    game.command(Command::Pause);
    finish(&mut game);
    for index in [1, 2] {
        game.command(Command::Visit(index));
        finish(&mut game);
    }
    let final_state = game.checkpoint().unwrap();
    game.command(Command::Replay);
    game.restore(&final_state).unwrap();
    assert!(game.status.won());
    assert!(!game.following);
    assert_eq!(game.route.cell(), LIGHTS[2]);
    assert_eq!(game.checkpoint().unwrap(), final_state);
    game.command(Command::Replay);
    assert_eq!(game.checkpoint().unwrap(), make().checkpoint().unwrap());
}

#[test]
fn rejected_snapshots_never_publish_the_staging_chart_or_reset_the_live_game() {
    let mut current = make();
    current.command(Command::Visit(1));
    finish(&mut current);
    current.command(Command::Visit(2));
    current.tick(Duration::ZERO).unwrap();
    current.tick(STEP / 2).unwrap();
    let expected = current.checkpoint().unwrap();
    let mut reference = make();
    reference.restore(&expected).unwrap();
    // Failed loads must preserve the frame already being displayed, including
    // any half-faded cells. Keep an independent copy of the pre-load weights.
    assert!(current.fade.is_active());
    reference.fade.clone_from(&current.fade);
    let new_game = make().checkpoint().unwrap();
    let mut bad = vec![vec![], vec![0; MAX_SLOT_BYTES + 1]];
    for offset in [0, 4, 6, 9, 38, new_game.len() - 1] {
        let mut bytes = new_game.clone();
        bytes[offset] ^= 1;
        bad.push(bytes);
        bad.push(new_game[..offset].to_vec());
    }
    let edits: [fn(&mut Checkpoint); 10] = [
        |s| s.cell = [u32::MAX; 2],
        |s| s.cell = [0, 0],
        |s| s.explored[32] ^= 4,
        |s| {
            s.explored = TileFog2d::new(GRID, Default::default())
                .unwrap()
                .save_exploration(1024)
                .unwrap()
        },
        |s| s.lit = [true; 3],
        |s| s.route = vec![LIGHTS[1]],
        |s| s.elapsed = STEP,
        |s| s.steps = 1,
        |s| s.steps = usize::MAX - 1,
        |s| {
            s.raised = true;
            s.cell = DRAWBRIDGE;
        },
    ];
    for change in edits {
        let mut decoded = Checkpoint::decode(&new_game).unwrap();
        change(&mut decoded);
        bad.push(decoded.encode().unwrap());
    }
    for bytes in bad {
        assert!(current.restore(&bytes).is_err());
        assert_eq!(current.checkpoint().unwrap(), expected);
        assert_eq!(current.fade.remaining(), reference.fade.remaining());
        assert_chart(&current, &reference);
    }
}
