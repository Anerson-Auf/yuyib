//! Events arriving between two redraws must see a consistent island and HUD.
use super::*;
use yuyib::platform::winit::dpi::PhysicalSize;

#[test]
fn the_next_key_sees_an_unflushed_chart_activation() {
    let size = hud::SIZE;
    let mut demo = Demo::new(size).unwrap();
    let at = marker(&mut demo, size, START);
    pointer(&mut demo, at);
    mouse(&mut demo, ElementState::Pressed);
    mouse(&mut demo, ElementState::Released);
    // No frame between clicking the chart and pressing an arrow.
    assert_ne!(demo.ui.input_state().unwrap().focused(), Some(model::MAP));
    assert!(demo.flush_for_key());
    let chart = demo.ui.input_state().unwrap().focused() == Some(model::MAP);
    demo.input.key(
        &mut demo.game.borrow_mut(),
        chart,
        KeyCode::ArrowRight,
        false,
    );
    demo.update(size, Duration::ZERO).unwrap();
    let game = demo.game.borrow();
    assert_eq!(game.map.cursor(), [16, 14]);
    assert!(!game.moving());
}

#[test]
fn after_resize_the_bottom_panel_cannot_start_a_world_gesture() {
    let mut demo = Demo::new(hud::SIZE).unwrap();
    demo.update(hud::SIZE, Duration::ZERO).unwrap();
    let small = Size::new(720, 704);
    let at = [420., 535.];
    assert!(
        demo.game
            .borrow()
            .view
            .local_position(at[0], at[1])
            .is_some()
    );
    assert!(hud::viewport(small).local_position(at[0], at[1]).is_none());
    demo.event(&WindowEvent::Resized(PhysicalSize::new(
        small.width,
        small.height,
    )));
    let camera = demo.game.borrow().camera;
    pointer(&mut demo, at);
    mouse(&mut demo, ElementState::Pressed);
    pointer(&mut demo, [485., 618.]);
    mouse(&mut demo, ElementState::Released);
    assert_eq!(demo.game.borrow().camera, camera);
    assert!(!demo.game.borrow().moving());
    demo.update(small, Duration::ZERO).unwrap();
    assert!(demo.viewport_ready);
    assert!(!demo.game.borrow().moving());
}

#[test]
fn pausing_while_a_control_is_held_retires_its_release_and_exposes_the_slot() {
    for size in [hud::SIZE, Size::new(320, 600)] {
        let mut demo = Demo::new(size).unwrap();
        let point = bounds(&mut demo, size, hud::BRIDGE).origin;
        pointer(&mut demo, [point.x + 5, point.y + 5].map(f64::from));
        mouse(&mut demo, ElementState::Pressed);
        demo.update(size, Duration::ZERO).unwrap();
        assert_eq!(
            demo.ui.input_state().unwrap().pressed(),
            Some(WidgetId::new(hud::BRIDGE))
        );
        demo.input
            .key(&mut demo.game.borrow_mut(), false, KeyCode::KeyP, false);
        demo.update(size, Duration::ZERO).unwrap();
        assert_eq!(demo.ui.input_state().unwrap().pressed(), None);
        assert!(
            demo.ui
                .cached_layout()
                .unwrap()
                .visible_bounds(WidgetId::new(hud::LOAD))
                .is_some()
        );
        mouse(&mut demo, ElementState::Released);
        demo.update(size, Duration::ZERO).unwrap();
        assert!(demo.game.borrow().status.paused);
        assert!(!demo.game.borrow().status.raised);
    }
}

#[test]
fn loading_in_the_background_never_starts_the_clock() {
    for event in [WindowEvent::Focused(false), WindowEvent::Occluded(true)] {
        let size = hud::SIZE;
        let mut demo = Demo::new(size).unwrap();
        button(&mut demo, size, hud::VISIT);
        demo.input
            .key(&mut demo.game.borrow_mut(), false, KeyCode::F5, false);
        demo.update(size, Duration::ZERO).unwrap();
        demo.game.borrow_mut().command(Command::Stop);
        demo.input
            .key(&mut demo.game.borrow_mut(), false, KeyCode::F9, false);
        demo.event(&event);
        for _ in 0..3 {
            demo.update(size, STEP * 4).unwrap();
        }
        let game = demo.game.borrow();
        assert!(game.status.paused);
        assert_eq!(game.route.destination(), Some(LIGHTS[0]));
        assert_eq!(game.route.cell(), START);
        assert_eq!(game.steps, 0);
    }
}
