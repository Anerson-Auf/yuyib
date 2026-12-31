use super::*;

fn reveal_one_step() -> Game {
    let mut game = game();
    game.travel([16, 14]);
    game.tick(Duration::ZERO).unwrap();
    game.tick(STEP).unwrap();
    assert!(!game.moving());
    assert!(game.fade.is_active());
    game
}

#[test]
fn the_chart_and_world_blend_together_without_spending_game_time() {
    let mut game = reveal_one_step();
    let cell = game
        .fog
        .changes()
        .find(|&(_, v)| v == TileVisibility2d::Visible)
        .unwrap()
        .0;
    let unknown = terrain::cells()
        .find(|&p| !game.fog.is_explored(p))
        .unwrap();
    let saved = game.checkpoint().unwrap();
    let first = game.pixel(cell);
    assert_eq!(game.visibility_amount(cell), 0.);
    let half = game.fade.remaining() / 2;
    game.tick(half).unwrap();
    let middle = game.pixel(cell);
    assert_ne!(middle, first);
    assert!((game.visibility_amount(cell) - 0.5).abs() < 0.001);
    game.command(Command::Pause);
    game.tick(Duration::ZERO).unwrap();
    game.tick(Duration::MAX).unwrap();
    assert_eq!(game.pixel(cell), middle);
    game.command(Command::Pause);
    game.tick(Duration::MAX).unwrap();
    assert_eq!(game.pixel(cell), middle);
    game.tick(half).unwrap();
    let full = game.pixel(cell);
    assert_ne!(middle, full);
    assert_eq!(game.visibility_amount(cell), 1.);
    assert_eq!(game.pixel(unknown), [13, 29, 47, 255]);
    assert_eq!(game.visibility_amount(unknown), 0.);
    assert!(!game.fade.is_active());
    assert_eq!(game.checkpoint().unwrap(), saved);
    assert_eq!(game.time, STEP);
    assert_eq!(
        game.images.patch_pixels_rgba8(
            model::CHART,
            &[(Point::new(cell[0] as i32, cell[1] as i32), full)]
        ),
        Ok(0)
    );
}

#[test]
fn split_and_catch_up_frames_reveal_the_same_cells_at_the_same_phase() {
    fn run(deltas: &[Duration]) -> Game {
        let mut game = game();
        game.travel(LIGHTS[1]);
        game.tick(Duration::ZERO).unwrap();
        game.tick(Duration::from_millis(37)).unwrap();
        for &dt in deltas {
            game.tick(dt).unwrap();
        }
        game
    }
    let tail = Duration::from_millis(41);
    let joined = run(&[STEP * 3 + tail]);
    let split = run(&[STEP / 2, STEP * 2, STEP / 2 + tail]);
    assert_eq!(joined.steps, 3);
    assert!(joined.fade.is_active());
    assert_eq!(joined.checkpoint().unwrap(), split.checkpoint().unwrap());
    assert_eq!(joined.fade.remaining(), split.fade.remaining());
    for cell in terrain::cells() {
        assert_eq!(joined.pixel(cell), split.pixel(cell), "{cell:?}");
        assert_eq!(
            joined.visibility_amount(cell),
            split.visibility_amount(cell),
            "{cell:?}"
        );
    }
}

#[test]
fn loading_in_the_middle_of_a_transition_drops_only_the_animation() {
    let mut game = reveal_one_step();
    let bytes = game.checkpoint().unwrap();
    game.tick(game.fade.remaining()).unwrap();
    let pixels: Vec<_> = terrain::cells().map(|p| game.pixel(p)).collect();
    let mut loading = reveal_one_step();
    loading.restore(&bytes).unwrap();
    assert!(!loading.fade.is_active());
    assert_eq!(loading.checkpoint().unwrap(), bytes);
    assert_eq!(
        terrain::cells()
            .map(|p| loading.pixel(p))
            .collect::<Vec<_>>(),
        pixels
    );
}

#[cfg(windows)]
#[test]
fn on_demand_rendering_stops_at_the_last_visible_transition() {
    let size = hud::SIZE;
    let mut demo = Demo::new(size).unwrap();
    assert!(!demo.update_ui(size, Duration::ZERO).unwrap());
    demo.game.borrow_mut().travel([16, 14]);
    assert!(demo.update_ui(size, Duration::ZERO).unwrap());
    assert!(demo.update_ui(size, STEP).unwrap());
    assert!(!demo.game.borrow().moving());
    let remaining = demo.game.borrow().fade.remaining();
    demo.event(&WindowEvent::Occluded(true));
    assert!(!demo.update_ui(size, Duration::from_secs(5)).unwrap());
    assert_eq!(demo.game.borrow().fade.remaining(), remaining);
    demo.event(&WindowEvent::Occluded(false));
    assert!(demo.update_ui(size, remaining / 2).unwrap());
    assert!(!demo.update_ui(size, remaining).unwrap());
    assert!(!demo.update_ui(size, Duration::from_secs(1)).unwrap());
}
