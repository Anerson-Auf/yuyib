use super::*;
use terrain::{Cell, DRAWBRIDGE};

const GOAL: Cell = [27, 14];

fn approach_bridge(demo: &mut Demo, size: Size) {
    demo.game.borrow_mut().daylight.set_value(80);
    let first = marker(demo, size, LIGHTS[0]);
    click(demo, size, first);
    {
        let mut game = demo.game.borrow_mut();
        finish(&mut game);
        assert_eq!(game.status.lit, [true, false, false]);
        // Approach from the central trail so the upper crossing isn't a tie.
        game.travel(START);
        finish(&mut game);
        assert_eq!(game.route.cell(), START);
        game.set_automatic(true);
    }
    let goal = marker(demo, size, GOAL);
    click(demo, size, goal);
    demo.update(size, STEP * 2).unwrap();
    let direct = {
        let game = demo.game.borrow();
        assert_eq!(game.route.cell(), [17, 14]);
        assert!(game.route.remaining().any(|p| p == DRAWBRIDGE));
        assert!(game.sky_time() > Duration::from_secs(20 * 3600));
        game.route.remaining().len()
    };
    button(demo, size, hud::BRIDGE);
    let mut game = demo.game.borrow_mut();
    assert!(game.status.raised && game.moving());
    assert_eq!(game.route.destination(), Some(GOAL));
    assert!(game.route.remaining().len() > direct);
    assert!(game.route.remaining().all(|p| p != DRAWBRIDGE));
    game.command(Command::Focus);
}

fn rgba(demo: &mut Demo, surface: &mut OffscreenRenderer) -> Vec<u8> {
    demo.delta = Duration::ZERO;
    surface
        .render_and_capture_rgba8(BACKGROUND, |frame| {
            demo.render(frame).unwrap();
        })
        .unwrap()
        .into_pixels()
}

#[test]
#[ignore = "requires a DX12 or Vulkan adapter"]
fn island_gpu_beam_route_restores_the_frame_after_zoom_and_radial_only_light() {
    let size = hud::SIZE;
    let mut demo = Demo::new(size).unwrap();
    let mut surface = OffscreenRenderer::new(size.width, size.height).unwrap();
    approach_bridge(&mut demo, size);
    let leave = || WindowEvent::CursorLeft {
        device_id: DeviceId::dummy(),
    };
    demo.event(&leave());
    let baseline = rgba(&mut demo, &mut surface);
    if std::env::var_os("YUYIB_BEACON_CAPTURE").is_some() {
        capture(&mut demo, &mut surface, "beam-route");
    }
    let (camera, view, time, sky, position) = {
        let game = demo.game.borrow();
        (
            game.camera,
            game.view,
            game.time,
            game.sky_time(),
            game.route.position(),
        )
    };

    // Shift the eight-second sweep by whole 230 ms walk cycles. The keeper
    // has exactly the same pose and the automatic clock hasn't advanced.
    demo.game.borrow_mut().time = time + Duration::from_millis(26 * 230);
    let shifted = rgba(&mut demo, &mut surface);
    demo.game.borrow_mut().time = time;
    let stride = size.width as usize * 4;
    let changed = baseline
        .chunks_exact(stride)
        .zip(shifted.chunks_exact(stride))
        .take(view.height() as usize)
        .map(|(a, b)| {
            a.chunks_exact(4)
                .zip(b.chunks_exact(4))
                .take(view.width() as usize)
                .filter(|(p, q)| p[0].abs_diff(q[0]) >= 8)
                .count()
        })
        .sum::<usize>();
    assert!(
        changed >= 64,
        "only {changed} world pixels responded to the beam"
    );
    drop(shifted);

    pointer(
        &mut demo,
        [f64::from(view.width()) / 2., f64::from(view.height()) / 2.],
    );
    demo.event(&WindowEvent::MouseWheel {
        device_id: DeviceId::dummy(),
        delta: MouseScrollDelta::LineDelta(0., 3.),
        phase: TouchPhase::Moved,
    });
    demo.event(&leave());
    {
        let mut game = demo.game.borrow_mut();
        assert!(game.camera.zoom() > camera.zoom());
        // Render just the lantern into the same GPU buffers. No simulation,
        // fog or HUD update should observe the temporary beacon override.
        game.status.lit[0] = false;
        surface.render_frame(BACKGROUND, |frame| demo.world.render(&game, frame).unwrap());
        game.status.lit[0] = true;
        game.command(Command::Focus);
        assert_eq!(game.camera, camera);
    }
    assert!(
        baseline == rgba(&mut demo, &mut surface),
        "restored island and HUD must match every RGBA byte"
    );
    drop(baseline);

    button(&mut demo, size, hud::PAUSE);
    demo.event(&leave());
    let paused = rgba(&mut demo, &mut surface);
    demo.update(size, Duration::from_secs(9)).unwrap();
    assert!(
        paused == rgba(&mut demo, &mut surface),
        "paused light sweep or route changed"
    );
    {
        let game = demo.game.borrow();
        assert!(game.status.paused && game.automatic());
        assert_eq!((game.time, game.sky_time()), (time, sky));
        assert_eq!(game.route.position(), position);
    }
    button(&mut demo, size, hud::PAUSE);
    let mut game = demo.game.borrow_mut();
    finish(&mut game);
    assert_eq!(game.route.cell(), GOAL);
    assert!(game.status.raised && game.time > time);
}
