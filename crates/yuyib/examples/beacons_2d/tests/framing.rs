use super::*;
use terrain::{Cell, DRAWBRIDGE, GRID, center};

const GOAL: Cell = [27, 14];

fn key(demo: &mut Demo, size: Size, code: KeyCode) {
    demo.input
        .key(&mut demo.game.borrow_mut(), None, code, false);
    demo.update(size, Duration::ZERO).unwrap();
}

fn overview_button(demo: &mut Demo, size: Size) {
    let scale = demo.ui.scale();
    let area = bounds(demo, scale.logical_size(size).unwrap(), 9);
    let point = [
        f64::from(area.origin.x) + f64::from(area.size.width) * 0.5,
        f64::from(area.origin.y) + f64::from(area.size.height) * 0.5,
    ];
    click(demo, size, point.map(|p| p * scale.factor()));
}

// The checkpoint includes the exact path, partial step and expedition time.
// The lighting mode and its clock are independent of the save slot.
fn trip_state(demo: &Demo) -> (Vec<u8>, Duration, bool) {
    let game = demo.game.borrow();
    (
        game.checkpoint().unwrap(),
        game.sky_time(),
        game.automatic(),
    )
}

fn visible(game: &Game, point: [f32; 2]) -> bool {
    let view = game.view;
    let size = [view.width(), view.height()];
    let pixel = game
        .camera
        .camera(view)
        .world_to_screen(point, size)
        .unwrap();
    (0..2).all(|i| (0.0..f64::from(size[i])).contains(&f64::from(pixel[i])))
}

fn whole_island(game: &Game) -> bool {
    [[0, 0], GRID.map(|n| n - 1)]
        .into_iter()
        .all(|p| visible(game, center(p)))
}

fn assert_framed(demo: &Demo) {
    let game = demo.game.borrow();
    assert!(!game.following && !whole_island(&game));
    assert_eq!(game.route.destination(), Some(GOAL));
    assert!(game.indicator().is_none());
    let [x, y] = game.route.position().map(|v| v as f32);
    let hero = [[x, y], [x, y - 1.0]];
    for point in hero.into_iter().chain(game.route.remaining().map(center)) {
        assert!(visible(&game, point), "outside the viewport: {point:?}");
    }
}

fn halfway(size: Size, factor: f64) -> Demo {
    let mut demo = Demo::new(size).unwrap();
    demo.ui.change_scale(factor).unwrap();
    demo.update(size, Duration::ZERO).unwrap();
    {
        let mut game = demo.game.borrow_mut();
        game.set_automatic(true);
        game.travel(GOAL);
    }
    demo.update(size, Duration::ZERO).unwrap();
    demo.update(size, STEP / 2).unwrap();
    {
        let mut game = demo.game.borrow_mut();
        assert_eq!(game.route.segment_elapsed(), STEP / 2);
        assert!(game.route.remaining().any(|cell| cell == DRAWBRIDGE));
        let view = game.view;
        let hero = game.route.position().map(|v| v as f32);
        game.camera.focus_at(view, hero, 4.0);
        assert!(game.following && !visible(&game, center(GOAL)));
    }
    demo.update(size, Duration::ZERO).unwrap();
    assert!(demo.game.borrow().indicator().is_some());
    demo
}

#[test]
fn idle_v_leaves_focus_alone_and_the_button_shows_the_whole_island() {
    let size = hud::SIZE;
    let mut demo = Demo::new(size).unwrap();
    demo.update(size, Duration::ZERO).unwrap();
    let home = demo.game.borrow().camera;
    let before = trip_state(&demo);
    key(&mut demo, size, KeyCode::KeyV);
    assert_eq!(demo.game.borrow().camera, home);
    assert!(demo.game.borrow().following);
    assert!(demo.game.borrow().indicator().is_none());
    overview_button(&mut demo, size);
    assert!(whole_island(&demo.game.borrow()));
    assert!(!demo.game.borrow().following);
    assert_eq!(trip_state(&demo), before);
}

#[test]
fn v_and_button_frame_once_m_resets_and_f_resumes_tracking() {
    let size = hud::SIZE;
    let mut demo = halfway(size, 1.0);
    let before = trip_state(&demo);
    key(&mut demo, size, KeyCode::KeyV);
    assert_framed(&demo);
    assert_eq!(trip_state(&demo), before);
    let framed = demo.game.borrow().camera;
    key(&mut demo, size, KeyCode::KeyV);
    assert_eq!(demo.game.borrow().camera, framed);
    key(&mut demo, size, KeyCode::KeyM);
    assert!(whole_island(&demo.game.borrow()));
    assert!((demo.game.borrow().camera.zoom() - 1.0).abs() < f32::EPSILON);
    overview_button(&mut demo, size);
    assert_framed(&demo);
    assert_eq!(demo.game.borrow().camera, framed);
    assert_eq!(trip_state(&demo), before);

    demo.update(size, STEP).unwrap();
    assert_eq!(demo.game.borrow().camera, framed);
    assert_ne!(demo.game.borrow().route.cell(), START);
    key(&mut demo, size, KeyCode::KeyF);
    assert!(demo.game.borrow().following);
    let focused = demo.game.borrow().camera;
    demo.update(size, STEP).unwrap();
    assert_ne!(demo.game.borrow().camera, focused);
}

#[test]
fn physical_indicator_click_at_fractional_dpi_does_not_replace_the_order() {
    let size = Size::new(480, 900);
    let mut demo = halfway(size, 1.5);
    let before = trip_state(&demo);
    let at = {
        let game = demo.game.borrow();
        let at = game.indicator().unwrap().position;
        // An ordinary world click here would shorten the trip to a nearer
        // cell on the same walkable trail.
        let [x, y] = game.camera.world_at(game.view, at).unwrap();
        assert!(
            game.route
                .remaining()
                .filter(|p| *p != GOAL)
                .map(center)
                .any(|[cx, cy]| (x - cx).abs() < 0.5 && (y - cy).abs() < 0.5)
        );
        at
    };
    click(&mut demo, size, at);
    assert_framed(&demo);
    assert_eq!(trip_state(&demo), before);
    assert!(!demo.input.held());
    key(&mut demo, size, KeyCode::KeyM);
    overview_button(&mut demo, size);
    assert_framed(&demo);
    assert_eq!(trip_state(&demo), before);
}

#[test]
fn paused_bridge_detour_hides_the_arrow_but_both_controls_frame_every_turn() {
    let size = Size::new(1728, 1056);
    let mut demo = halfway(size, 1.5);
    key(&mut demo, size, KeyCode::KeyB);
    {
        let game = demo.game.borrow();
        assert!(game.status.raised && game.indicator().is_some());
        assert!(game.route.remaining().all(|p| p != DRAWBRIDGE));
        assert!(game.route.remaining().any(|p| p[1] != GOAL[1]));
    }
    key(&mut demo, size, KeyCode::KeyP);
    assert!(demo.game.borrow().status.paused);
    assert!(demo.game.borrow().indicator().is_none());
    let paused = trip_state(&demo);
    key(&mut demo, size, KeyCode::KeyV);
    assert_framed(&demo);
    let framed = demo.game.borrow().camera;
    key(&mut demo, size, KeyCode::KeyM);
    assert!(whole_island(&demo.game.borrow()));
    overview_button(&mut demo, size);
    demo.update(size, STEP * 4).unwrap();
    assert_framed(&demo);
    assert_eq!(demo.game.borrow().camera, framed);
    assert_eq!(trip_state(&demo), paused);
}
