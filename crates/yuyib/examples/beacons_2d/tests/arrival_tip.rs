use super::*;
use yuyib::platform::winit::keyboard::PhysicalKey;

const FRAME_PATH: u64 = 9;

fn hover(demo: &mut Demo, size: Size, cursor: [f64; 2]) {
    pointer(demo, cursor);
    demo.update(size, Duration::ZERO).unwrap();
    assert!(demo.tips.visible().is_none());
    let deadline = demo.tips.timer.deadline().unwrap();
    demo.tips
        .update(&demo.ui, &mut demo.game.borrow_mut(), deadline);
}

fn itinerary_tip(size: Size, scale: f64) -> Demo {
    let mut demo = Demo::new(size).unwrap();
    demo.delta = Duration::ZERO;
    demo.ui.change_scale(scale).unwrap();
    {
        let mut game = demo.game.borrow_mut();
        game.command(Command::Visit(0));
        for i in [1, 2] {
            game.command(Command::Append);
            game.command(Command::Visit(i));
        }
    }
    demo.update(size, Duration::ZERO).unwrap();
    demo.game.borrow_mut().command(Command::FramePath);
    let logical = demo.ui.scale().logical_size(size).unwrap();
    let area = bounds(&mut demo, logical, FRAME_PATH);
    let center = [
        f64::from(area.origin.x) + f64::from(area.size.width) / 2.,
        f64::from(area.origin.y) + f64::from(area.size.height) / 2.,
    ];
    hover(&mut demo, size, center.map(|v| v * scale));
    demo
}

fn check_arrivals(demo: &Demo) {
    let game = demo.game.borrow();
    let tip = demo.tips.visible().unwrap();
    assert_eq!(tip.target, WidgetId::new(FRAME_PATH));
    assert_eq!(demo.tips.timer.deadline(), None);
    assert!(game.preview_goal().is_none() && game.preview_outcome().is_none());
    assert!(game.preview_cells().next().is_none());
    let mut lines = tip.text.lines().skip_while(|s| !s.starts_with("1. "));
    for (i, goal) in LIGHTS.into_iter().enumerate() {
        let steps = game.route.remaining().position(|p| p == goal).unwrap() + 1;
        let eta = STEP * u32::try_from(steps).unwrap() - game.route.segment_elapsed();
        if i + 1 == LIGHTS.len() {
            assert_eq!(eta, game.route.remaining_duration().unwrap());
        }
        let tenths = eta.as_nanos().div_ceil(100_000_000);
        let expected = format!(
            "{}. {}  ·  {},{} с",
            i + 1,
            terrain::NAMES[i],
            tenths / 10,
            tenths % 10
        );
        assert_eq!(lines.next(), Some(expected.as_str()), "{}", tip.text);
    }
}

#[test]
fn arrival_times_refresh_in_place_and_chart_hover_keeps_its_own_forecast() {
    let size = hud::SIZE;
    let mut demo = itinerary_tip(size, 1.);
    check_arrivals(&demo);
    let mut remaining = demo.game.borrow().route.remaining_duration().unwrap();
    for dt in [STEP / 2, STEP - STEP / 2] {
        demo.update(size, dt).unwrap();
        remaining -= dt;
        assert_eq!(
            demo.game.borrow().route.remaining_duration(),
            Some(remaining)
        );
        check_arrivals(&demo);
    }

    // At the next cell centre a return to the start is exactly one step.
    let start = marker(&mut demo, size, START);
    hover(&mut demo, size, start);
    let tip = demo.tips.visible().unwrap();
    assert_eq!(tip.target, model::MAP);
    assert!(tip.text.ends_with("\n1 шаг  ·  0,2 с"), "{}", tip.text);
    assert!(!tip.text.contains(terrain::NAMES[0]));
    let game = demo.game.borrow();
    assert_eq!(game.preview_goal(), Some(START));
    assert!(game.preview_cells().eq([START]));
    assert!(game.route.waypoints().eq(LIGHTS));
}

#[test]
#[ignore = "requires a DX12 or Vulkan adapter"]
fn island_gpu_arrival_tip_leaves_the_hud_uncovered() {
    let mut target = OffscreenRenderer::new(hud::SIZE.width, hud::SIZE.height).unwrap();
    for (name, size, scale) in [
        ("itinerary-tip", hud::SIZE, 1.),
        ("itinerary-tip-small", Size::new(477, 900), 1.5),
    ] {
        let mut demo = itinerary_tip(size, scale);
        target.resize(size.width, size.height).unwrap();
        if std::env::var_os("YUYIB_BEACON_CAPTURE").is_some() {
            capture(&mut demo, &mut target, name);
        }
        let mut render = |demo: &mut Demo| {
            target
                .render_and_capture_rgba8(BACKGROUND, |frame| {
                    demo.render(frame).unwrap();
                })
                .unwrap()
                .into_pixels()
        };
        let shown = render(&mut demo);
        check_arrivals(&demo);
        // Dismiss only the overlay, keeping the button hovered in both frames.
        assert!(
            demo.tips
                .key(PhysicalKey::Code(KeyCode::Escape), false, false)
        );
        let hidden = render(&mut demo);
        assert!(demo.tips.visible().is_none());
        assert!(shown != hidden, "{name} was not drawn");
        let view = demo.game.borrow().view;
        for (i, (a, b)) in shown
            .chunks_exact(4)
            .zip(hidden.chunks_exact(4))
            .enumerate()
        {
            if a != b {
                let i = u32::try_from(i).unwrap();
                let x = f64::from(i % size.width) + 0.5;
                let y = f64::from(i / size.width) + 0.5;
                assert!(
                    view.local_position(x, y).is_some(),
                    "{name} covered HUD at {x}, {y}"
                );
            }
        }
    }
}
