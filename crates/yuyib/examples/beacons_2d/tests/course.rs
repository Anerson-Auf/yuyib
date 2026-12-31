use super::*;

fn check_hover_pixels(demo: &mut Demo, target: &mut OffscreenRenderer) {
    let mut game = demo.game.borrow_mut();
    assert!(game.indicator_hot);
    let marker = game.indicator().unwrap();
    let [cx, cy] = marker.position;
    let [dx, dy] = marker.direction;
    assert!(dx > 0.0 && dy < 0.0);
    let (sin, cos) = dy.atan2(dx).sin_cos();
    let radius = f64::from(game.indicator_size()) * 0.5;
    assert!((radius - 27.0).abs() < 0.01);
    let inset = f64::from(game.view.x() + game.view.width()) - cx;
    assert!((radius..=3.0 * radius).contains(&inset));

    // Keep the real pointer, route and camera fixed. Demo::render would
    // update hover again and also draw the chart and its tooltips.
    let width = target.size()[0];
    let mut world = |game: &Game| {
        target
            .render_and_capture_rgba8(BACKGROUND, |frame| demo.world.render(game, frame).unwrap())
            .unwrap()
            .into_pixels()
    };
    game.indicator_hot = false;
    let normal = world(&game);
    game.indicator_hot = true;
    let hot = world(&game);

    let mut gold_tip = false;
    let mut mint_tail = 0;
    for (i, (before, after)) in normal.chunks_exact(4).zip(hot.chunks_exact(4)).enumerate() {
        let i = u32::try_from(i).unwrap();
        let x = f64::from(i % width) + 0.5;
        let y = f64::from(i / width) + 0.5;
        let along = (x - cx) * cos + (y - cy) * sin;
        if before == after {
            if gold_tip || before[0] <= 235 || before[1] <= 185 || before[2] >= before[1] {
                continue;
            }
            let across = (y - cy) * cos - (x - cx) * sin;
            gold_tip = (along - radius * 0.5).abs() < 2.0 && across.abs() < 2.0;
            continue;
        }
        assert!(
            game.view.local_position(x, y).is_some() && (x - cx).hypot(y - cy) <= radius,
            "hover escaped the marker at ({x}, {y})"
        );
        if along < 0.0 && after[1] > 200 && after[2] > 160 && after[2] > after[0] {
            mint_tail += 1;
        }
    }
    assert!(
        gold_tip && mint_tail >= 8,
        "gold tip={gold_tip}, mint pixels={mint_tail}"
    );
}

#[test]
#[ignore = "requires a DX12 or Vulkan adapter"]
fn island_gpu_course_hover_and_click_frame_the_route_at_scaled_dpi() {
    let size = Size::new(480, 900);
    let mut demo = Demo::new(size).unwrap();
    let mut target = OffscreenRenderer::new(size.width, size.height).unwrap();
    let save = std::env::var_os("YUYIB_BEACON_CAPTURE").is_some();
    demo.delta = Duration::ZERO;
    demo.ui.change_scale(1.5).unwrap();
    demo.game.borrow_mut().daylight.set_value(80);
    demo.update(size, Duration::ZERO).unwrap();
    let logical = demo.ui.scale().logical_size(size).unwrap();
    let goal = marker(&mut demo, logical, LIGHTS[1]).map(|v| v * 1.5);
    click(&mut demo, size, goal);
    demo.event(&WindowEvent::CursorLeft {
        device_id: DeviceId::dummy(),
    });
    let (position, camera, time) = {
        let mut game = demo.game.borrow_mut();
        assert!(game.following && game.route.destination() == Some(LIGHTS[1]));
        let view = game.view;
        game.camera.focus_at(view, terrain::center(START), 4.0);
        assert!(!game.indicator_hot);
        (game.indicator().unwrap().position, game.camera, game.time)
    };
    if save {
        capture(&mut demo, &mut target, "course");
    }
    pointer(&mut demo, position);
    demo.update(size, Duration::ZERO).unwrap();
    check_hover_pixels(&mut demo, &mut target);
    if save {
        capture(&mut demo, &mut target, "course-hover");
    }
    assert_eq!(demo.game.borrow().camera, camera);
    click(&mut demo, size, position);
    if save {
        capture(&mut demo, &mut target, "course-framed");
    }
    let game = demo.game.borrow();
    assert_eq!(game.time, time);
    assert_eq!(game.route.destination(), Some(LIGHTS[1]));
    assert!(game.indicator().is_none() && !game.indicator_hot);
    let view = game.view;
    let (origin, span) = game
        .camera
        .camera(view)
        .viewport([view.width(), view.height()])
        .unwrap();
    for cell in std::iter::once(START).chain(game.route.remaining()) {
        let p = terrain::center(cell);
        assert!(
            (0..2).all(|i| (origin[i]..origin[i] + span[i]).contains(&p[i])),
            "{cell:?}"
        );
    }
}
