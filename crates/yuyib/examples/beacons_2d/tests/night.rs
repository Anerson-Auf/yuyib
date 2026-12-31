use super::*;
use model::TIME;

#[test]
fn clock_drag_uses_the_captured_track_and_does_not_move_the_world() {
    for (size, scale) in [(hud::SIZE, 1.), (Size::new(480, 900), 1.5)] {
        let mut demo = Demo::new(size).unwrap();
        demo.ui.change_scale(scale).unwrap();
        let logical = demo.ui.scale().logical_size(size).unwrap();
        demo.game.borrow_mut().command(Command::Pause);
        demo.update(size, Duration::ZERO).unwrap();
        let track = bounds(&mut demo, logical, TIME.get());
        let center = [
            (f64::from(track.origin.x) + f64::from(track.size.width / 2)) * scale,
            (f64::from(track.origin.y) + f64::from(track.size.height / 2)) * scale,
        ];
        let left = [1., center[1] - 25.];
        let right = [f64::from(size.width) - 1., center[1] + 30.];
        pointer(&mut demo, center);
        mouse(&mut demo, ElementState::Pressed);
        demo.update(size, Duration::ZERO).unwrap();
        for (cursor, expected) in [(left, 0), (right, 96), (center, 48), (left, 0)] {
            pointer(&mut demo, cursor);
            demo.update(size, STEP).unwrap();
            let game = demo.game.borrow();
            assert!(game.daylight.dragging());
            assert_eq!(game.daylight.value(), expected);
            assert_eq!(demo.ui.input_state().unwrap().pressed(), Some(TIME));
            assert_eq!(game.route.cell(), START);
            assert!(game.status.paused && game.following);
        }
        // Escape cancels the gesture without closing the pause panel.
        assert!(
            demo.input
                .cancel_press(&mut demo.game.borrow_mut(), &mut demo.ui)
        );
        mouse(&mut demo, ElementState::Released);
        demo.update(size, Duration::ZERO).unwrap();
        assert_eq!(demo.game.borrow().daylight.value(), 48);

        pointer(&mut demo, center);
        mouse(&mut demo, ElementState::Pressed);
        pointer(&mut demo, right);
        mouse(&mut demo, ElementState::Released);
        demo.update(size, Duration::ZERO).unwrap();
        {
            let game = demo.game.borrow();
            assert!(!game.daylight.dragging());
            assert_eq!(game.daylight.value(), 96);
        }
        let slider = demo
            .ui
            .tree()
            .root()
            .children()
            .iter()
            .find(|w| w.id() == TIME)
            .unwrap();
        assert_eq!(slider.slider_range().unwrap().value(), 96);
        assert!(slider.accessible_label().unwrap().contains("24:00"));
        demo.ui
            .control_input(size, yuyib::ui::KeyboardInput::Enter)
            .unwrap();
        demo.update(size, Duration::ZERO).unwrap();
        assert_eq!(demo.game.borrow().daylight.value(), 25);
        demo.game.borrow_mut().command(Command::Pause);
        demo.update(size, Duration::ZERO).unwrap();
        assert_eq!(demo.ui.cached_layout().unwrap().visible_bounds(TIME), None);
    }
}

#[test]
fn pause_reflows_at_the_slider_and_save_thresholds() {
    let mut demo = Demo::new(hud::SIZE).unwrap();
    demo.game.borrow_mut().command(Command::Pause);
    for [w, h] in [
        [1, 1],
        [203, 300],
        [204, 271],
        [204, 272],
        [214, 320],
        [269, 300],
        [270, 200],
        [270, 201],
        [280, 255],
        [280, 256],
        [284, 344],
        [320, 365],
        [320, 420],
        [420, 680],
        [729, 490],
        [730, 490],
        [1152, 704],
    ] {
        let size = Size::new(w, h);
        demo.update(size, Duration::ZERO).unwrap();
        let layout = demo.ui.cached_layout().unwrap();
        let view = demo.game.borrow().view;
        let enough = (w >= 270 && view.height() >= 159) || (w >= 204 && view.height() >= 230);
        let save = enough && view.height() >= 214;
        let rect = layout.visible_bounds(TIME);
        assert_eq!(rect.is_some(), enough);
        let mut areas = Vec::new();
        let auto = WidgetId::new(hud::AUTO);
        for id in [
            TIME,
            auto,
            WidgetId::new(hud::SAVE),
            WidgetId::new(hud::LOAD),
        ] {
            let bounds = layout.visible_bounds(id);
            if id == auto {
                assert_eq!(bounds.is_some(), enough);
            } else if id != TIME {
                assert_eq!(bounds.is_some(), save);
            }
            if let Some(bounds) = bounds {
                assert_eq!(Some(bounds), layout.bounds(id));
                assert!(bounds.origin.x >= 0 && bounds.origin.y >= 0);
                assert!(bounds.origin.x as u32 + bounds.size.width <= view.width());
                assert!(bounds.origin.y as u32 + bounds.size.height <= view.height());
                for &other in &areas {
                    assert_eq!(UiClipRect::new(other).intersection(bounds), None);
                }
                areas.push(bounds);
            }
        }
    }
}

#[test]
fn automatic_lighting_uses_the_mounted_toggle_and_keeps_its_mode_on_load() {
    let size = hud::SIZE;
    let mut demo = Demo::new(size).unwrap();
    let options = options::parse(["--cycle", "--time", "17:45"].map(Into::into)).unwrap();
    let options::Launch::Play(play) = options else {
        panic!("expected game")
    };
    demo.open(play);
    assert!(demo.game.borrow().automatic());
    assert_eq!(demo.game.borrow().daylight.value(), 71);
    button(&mut demo, size, hud::PAUSE);
    button(&mut demo, size, hud::AUTO);
    assert!(!demo.game.borrow().automatic());
    button(&mut demo, size, hud::SAVE);
    demo.input
        .key(&mut demo.game.borrow_mut(), None, KeyCode::KeyC, false);
    demo.update(size, Duration::ZERO).unwrap();
    button(&mut demo, size, hud::LOAD);
    demo.update(size, Duration::MAX).unwrap();
    assert!(demo.game.borrow().automatic());
    assert_eq!(demo.game.borrow().daylight.value(), 71);
}

#[test]
#[ignore = "requires a DX12 or Vulkan adapter"]
fn island_gpu_lights_pause_and_return_to_noon_on_one_device() {
    let size = hud::SIZE;
    let mut demo = Demo::new(size).unwrap();
    let mut surface = OffscreenRenderer::new(size.width, size.height).unwrap();
    for i in [0, 1] {
        let mut game = demo.game.borrow_mut();
        game.command(Command::Visit(i));
        finish(&mut game);
    }
    demo.game.borrow_mut().command(Command::Overview);
    demo.update(size, Duration::ZERO).unwrap();
    let mut scene = |step| {
        let mut game = demo.game.borrow_mut();
        game.daylight.set_value(step);
        surface
            .render_and_capture_rgba8(BACKGROUND, |frame| {
                demo.world.render(&game, frame).unwrap();
            })
            .unwrap()
            .pixels()
            .to_vec()
    };
    let noon = scene(48);
    let midnight = scene(0);
    assert!(midnight == scene(96), "the clock must wrap without a jump");
    assert!(
        noon == scene(48),
        "split sprite runs must not leak into the day"
    );
    let [w, h] = {
        let view = demo.game.borrow().view;
        [view.width() as usize, view.height() as usize]
    };
    let light = |pixels: &[u8]| -> u64 {
        pixels
            .chunks_exact(size.width as usize * 4)
            .take(h)
            .flat_map(|row| row[..w * 4].chunks_exact(4))
            .map(|rgba| rgba[..3].iter().copied().map(u64::from).sum::<u64>())
            .sum()
    };
    let day = light(&noon);
    let night = light(&midnight);
    assert!(night < day * 3 / 4 && night > day / 10, "{night} / {day}");
    demo.game.borrow_mut().daylight.set_value(0);
    capture(&mut demo, &mut surface, "midnight");
    demo.game.borrow_mut().daylight.set_value(74);
    assert_eq!(capture(&mut demo, &mut surface, "dusk").uploads, 0);
    demo.game.borrow_mut().daylight.set_value(84);
    demo.game.borrow_mut().command(Command::Automatic(true));
    button(&mut demo, size, hud::PAUSE);
    assert!(demo.ui.focus_control(size, TIME).unwrap());
    assert_eq!(capture(&mut demo, &mut surface, "clock").uploads, 0);
    let area = bounds(&mut demo, size, TIME.get());
    pointer(
        &mut demo,
        [area.origin.x + 3, area.origin.y + 21].map(f64::from),
    );
    mouse(&mut demo, ElementState::Pressed);
    assert_eq!(capture(&mut demo, &mut surface, "drag").uploads, 0);
    assert!(demo.game.borrow().daylight.dragging());
    mouse(&mut demo, ElementState::Released);
    demo.update(size, Duration::ZERO).unwrap();
    for (name, w, h, scale, step) in [
        ("clock-pocket", 204, 272, 1., 0),
        ("clock-phone", 321, 480, 1.5, 96),
        ("clock-tiny", 270, 159, 1., 48),
        ("clock-min", 270, 201, 1., 20),
        ("clock-low", 284, 344, 1., 0),
        ("clock-left", 317, 600, 1., 26),
        ("clock-center", 318, 600, 1., 56),
        ("clock-break", 343, 600, 1., 65),
        ("clock-wide", 344, 600, 1., 70),
        ("clock-slim", 280, 256, 1., 25),
        ("clock-tall", 480, 900, 1.5, 96),
        ("clock-scaled", 1395, 884, 1.25, 68),
    ] {
        demo.game.borrow_mut().daylight.set_value(step);
        demo.ui.change_scale(scale).unwrap();
        surface.resize(w, h).unwrap();
        capture(&mut demo, &mut surface, name);
    }
}
