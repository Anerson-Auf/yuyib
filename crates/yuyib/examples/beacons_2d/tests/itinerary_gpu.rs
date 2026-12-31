use super::*;

fn snapshot(demo: &mut Demo, target: &mut OffscreenRenderer, name: &str, chart: bool) {
    let first = capture(demo, target, name);
    target
        .render_and_capture_rgba8(BACKGROUND, |frame| {
            let again = demo.render(frame).unwrap();
            assert_eq!(again.images, first.images, "{name}");
            assert_eq!((again.uploads, again.uploaded_bytes), (0, 0), "{name}");
        })
        .unwrap();

    let layout = demo.ui.cached_layout().unwrap();
    assert_eq!(layout.visible_bounds(model::MAP).is_some(), chart, "{name}");
    let mut controls = Vec::new();
    for widget in demo.ui.tree().root().children() {
        if !widget.is_custom() && !matches!(widget.kind(), yuyib::ui::WidgetKind::Button(_)) {
            continue;
        }
        let Some(area) = layout.visible_bounds(widget.id()) else {
            continue;
        };
        assert_eq!(layout.bounds(widget.id()), Some(area), "{name}");
        for &other in &controls {
            assert_eq!(UiClipRect::new(other).intersection(area), None, "{name}");
        }
        controls.push(area);
    }
}

fn framed(demo: &mut Demo, target: &mut OffscreenRenderer, name: &str) {
    let [w, h] = target.size();
    demo.update(Size::new(w, h), Duration::ZERO).unwrap();
    demo.game.borrow_mut().command(Command::FramePath);
    snapshot(demo, target, name, true);

    let game = demo.game.borrow();
    assert!(game.route.waypoints().eq(LIGHTS));
    assert!(!game.status.appending);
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
            "{name} missed {cell:?}"
        );
    }
}

#[test]
#[ignore = "requires a DX12 or Vulkan adapter"]
fn island_gpu_itinerary_frames_the_queue_and_keeps_scaled_controls_separate() {
    let size = hud::SIZE;
    let mut demo = Demo::new(size).unwrap();
    let mut target = OffscreenRenderer::new(size.width, size.height).unwrap();
    demo.delta = Duration::ZERO;
    demo.game.borrow_mut().daylight.set_value(80);
    demo.game.borrow_mut().command(Command::Visit(0));
    demo.update(size, Duration::ZERO).unwrap();
    button(&mut demo, size, hud::APPEND);
    demo.event(&WindowEvent::CursorLeft {
        device_id: DeviceId::dummy(),
    });
    {
        let mut game = demo.game.borrow_mut();
        assert!(game.status.appending);
        game.command(Command::Visit(1));
        assert!(!game.status.appending);
        game.command(Command::Append);
        game.command(Command::Visit(2));
    }
    framed(&mut demo, &mut target, "itinerary");
    demo.ui.change_scale(1.5).unwrap();
    target.resize(477, 900).unwrap(); // 318 × 600 logical
    framed(&mut demo, &mut target, "itinerary-small");

    // At overview zoom both the chart and the world have to separate the
    // repeated stop from its two immediate neighbours.
    let close = [[16, 14], [17, 14], [16, 14], [16, 15]];
    {
        let mut game = demo.game.borrow_mut();
        game.command(Command::Stop);
        game.travel(close[0]);
        for &cell in &close[1..] {
            game.command(Command::Append);
            game.travel(cell);
        }
        game.command(Command::Overview);
    }
    snapshot(&mut demo, &mut target, "itinerary-close", true);
    assert!(demo.game.borrow().route.waypoints().eq(close));

    let tiny = Size::new(321, 480); // 214 × 320 logical
    target.resize(tiny.width, tiny.height).unwrap();
    {
        let mut game = demo.game.borrow_mut();
        game.command(Command::Stop);
        game.command(Command::Visit(0));
        game.command(Command::Append);
    }
    demo.update(tiny, Duration::ZERO).unwrap();
    demo.update(tiny, STEP).unwrap();
    snapshot(&mut demo, &mut target, "itinerary-tiny", false);
    let game = demo.game.borrow();
    assert!(game.status.appending);
    assert!(game.route.waypoints().eq([LIGHTS[0]]));
    assert_eq!(game.time, Duration::ZERO);
}
