use super::*;
use yuyib::platform::winit::keyboard::ModifiersState;

const TRAIL: terrain::Cell = [START[0] + 1, START[1]];

fn travelling() -> Demo {
    let mut demo = Demo::new(hud::SIZE).unwrap();
    button(&mut demo, hud::SIZE, hud::VISIT);
    demo.update(hud::SIZE, STEP / 2).unwrap();
    assert!(demo.game.borrow().route.waypoints().eq([LIGHTS[0]]));
    assert_eq!(demo.game.borrow().route.segment_elapsed(), STEP / 2);
    demo
}

fn world_point(demo: &Demo) -> [f64; 2] {
    let game = demo.game.borrow();
    let view = game.view;
    let point = game
        .camera
        .camera(view)
        .world_to_screen(terrain::center(TRAIL), [view.width(), view.height()])
        .unwrap()
        .map(f64::from);
    assert_eq!(game.pick(point), Some(TRAIL));
    assert!(!game.indicator_at(point));
    point
}

fn shift(demo: &mut Demo, held: bool) {
    let keys = if held {
        ModifiersState::SHIFT
    } else {
        ModifiersState::empty()
    };
    demo.event(&WindowEvent::ModifiersChanged(keys.into()));
    assert_eq!(demo.game.borrow().shift, held);
}

#[test]
fn shift_up_before_redraw_keeps_exactly_one_append_per_chart_and_world_click() {
    for redraw_held in [false, true] {
        let mut demo = travelling();
        let chart = marker(&mut demo, hud::SIZE, LIGHTS[1]);
        let world = world_point(&demo);
        let order = [LIGHTS[0], LIGHTS[1], TRAIL];
        for (point, expected) in [(chart, &order[..2]), (world, &order[..])] {
            shift(&mut demo, true);
            pointer(&mut demo, point);
            mouse(&mut demo, ElementState::Pressed);
            if redraw_held {
                // Shift changed before the press, so a delayed HUD refresh
                // cannot invalidate this gesture.
                demo.update(hud::SIZE, Duration::ZERO).unwrap();
                assert!(demo.input.held(), "fresh Shift press at {point:?}");
            }
            mouse(&mut demo, ElementState::Released);
            // The UI can still have both halves of a chart click queued here.
            shift(&mut demo, false);
            demo.update(hud::SIZE, Duration::ZERO).unwrap();
            let game = demo.game.borrow();
            assert_eq!(
                game.route.waypoints().collect::<Vec<_>>(),
                expected,
                "redraw while held: {redraw_held}"
            );
            assert_eq!(game.route.segment_elapsed(), STEP / 2);
            assert!(!game.status.appending);
        }
    }
}

#[test]
fn changing_mode_during_a_press_cancels_it_and_append_accepts_one_fresh_choice() {
    let mut demo = travelling();
    let point = marker(&mut demo, hud::SIZE, LIGHTS[1]);
    pointer(&mut demo, point);
    mouse(&mut demo, ElementState::Pressed);
    shift(&mut demo, true);
    mouse(&mut demo, ElementState::Released);
    demo.update(hud::SIZE, Duration::ZERO).unwrap();
    assert!(demo.game.borrow().route.waypoints().eq([LIGHTS[0]]));

    // Both Shift and explicit selection extend the trip, but switching
    // selection mode must still retire a world press made under Shift.
    let point = world_point(&demo);
    pointer(&mut demo, point);
    mouse(&mut demo, ElementState::Pressed);
    assert!(demo.flush_input());
    demo.game.borrow_mut().command(Command::Append);
    mouse(&mut demo, ElementState::Released);
    shift(&mut demo, false);
    demo.update(hud::SIZE, Duration::ZERO).unwrap();
    let mut game = demo.game.borrow_mut();
    assert!(game.status.appending);
    assert!(game.route.waypoints().eq([LIGHTS[0]]));
    game.travel(LIGHTS[1]);
    assert!(!game.status.appending);
    assert!(game.route.waypoints().eq([LIGHTS[0], LIGHTS[1]]));
    game.travel(TRAIL);
    assert!(game.route.waypoints().eq([TRAIL]));
}

#[test]
fn replacing_a_route_with_the_same_destination_retires_both_presses_before_redraw() {
    for chart in [false, true] {
        let mut demo = travelling();
        {
            let mut game = demo.game.borrow_mut();
            game.command(Command::Append);
            game.travel(LIGHTS[1]);
            assert!(game.route.waypoints().eq([LIGHTS[0], LIGHTS[1]]));
        }
        demo.update(hud::SIZE, Duration::ZERO).unwrap();
        let point = if chart {
            marker(&mut demo, hud::SIZE, LIGHTS[2])
        } else {
            world_point(&demo)
        };
        pointer(&mut demo, point);
        mouse(&mut demo, ElementState::Pressed);
        assert!(demo.flush_input());
        assert!(demo.input.held());
        if chart {
            assert_eq!(demo.ui.input_state().unwrap().pressed(), Some(model::MAP));
        }
        demo.game.borrow_mut().travel(LIGHTS[1]);
        let replacement = demo.game.borrow().order_key();
        assert!(demo.game.borrow().route.waypoints().eq([LIGHTS[1]]));
        mouse(&mut demo, ElementState::Released);
        demo.update(hud::SIZE, Duration::ZERO).unwrap();
        assert_eq!(
            demo.game.borrow().order_key(),
            replacement,
            "chart: {chart}"
        );
    }
}

#[test]
fn focus_loss_clears_shift_and_capture_even_if_play_resumes_before_release() {
    let mut demo = travelling();
    let point = marker(&mut demo, hud::SIZE, LIGHTS[1]);
    shift(&mut demo, true);
    pointer(&mut demo, point);
    mouse(&mut demo, ElementState::Pressed);
    assert!(demo.flush_input());
    assert_eq!(demo.ui.input_state().unwrap().pressed(), Some(model::MAP));
    demo.event(&WindowEvent::Focused(false));
    assert!(demo.game.borrow().status.paused);
    assert!(!demo.input.held());
    assert!(!demo.game.borrow().shift);
    demo.event(&WindowEvent::Focused(true));
    demo.game.borrow_mut().command(Command::Pause);
    assert!(demo.game.borrow().moving());
    pointer(&mut demo, point);
    mouse(&mut demo, ElementState::Released);
    demo.update(hud::SIZE, Duration::ZERO).unwrap();
    assert!(demo.game.borrow().route.waypoints().eq([LIGHTS[0]]));
    click(&mut demo, hud::SIZE, point);
    assert!(demo.game.borrow().route.waypoints().eq([LIGHTS[1]]));
}
