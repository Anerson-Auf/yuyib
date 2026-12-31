use super::*;
use MouseScrollDelta::{LineDelta, PixelDelta};
use model::TIME;

fn paused_clock(size: Size, scale: f64) -> (Demo, [f64; 2]) {
    let mut demo = Demo::new(size).unwrap();
    demo.ui.change_scale(scale).unwrap();
    demo.game.borrow_mut().command(Command::Pause);
    demo.update(size, Duration::ZERO).unwrap();
    let logical = demo.ui.scale().logical_size(size).unwrap();
    let area = bounds(&mut demo, logical, TIME.get());
    let center = [
        (f64::from(area.origin.x) + f64::from(area.size.width / 2)) * scale,
        (f64::from(area.origin.y) + f64::from(area.size.height / 2)) * scale,
    ];
    (demo, center)
}

fn wheel(demo: &mut Demo, size: Size, delta: MouseScrollDelta) -> u32 {
    demo.event(&WindowEvent::MouseWheel {
        device_id: DeviceId::dummy(),
        delta,
        phase: TouchPhase::Moved,
    });
    demo.update(size, Duration::ZERO).unwrap();
    demo.game.borrow().daylight.value()
}

#[test]
fn lines_need_focus_and_hover_and_zoom_the_world_again_after_resume() {
    let size = hud::SIZE;
    let (mut demo, center) = paused_clock(size, 1.);
    let camera = demo.game.borrow().camera;
    let resume = WidgetId::new(hud::PAUSE);
    assert!(demo.ui.focus_control(size, resume).unwrap());
    pointer(&mut demo, center);
    demo.update(size, Duration::ZERO).unwrap();
    let state = demo.ui.input_state().unwrap();
    assert_eq!(state.hovered(), Some(TIME));
    assert_eq!(state.focused(), Some(resume));
    assert_eq!(wheel(&mut demo, size, LineDelta(0., 1.)), 48);

    assert!(demo.ui.focus_control(size, TIME).unwrap());
    pointer(&mut demo, [1., center[1]]);
    assert_eq!(wheel(&mut demo, size, LineDelta(0., -1.)), 48);
    assert_eq!(demo.ui.input_state().unwrap().focused(), Some(TIME));
    pointer(&mut demo, center);
    assert_eq!(wheel(&mut demo, size, LineDelta(0., 0.5)), 48);
    assert_eq!(wheel(&mut demo, size, LineDelta(0., 0.5)), 49);
    // Refreshing the clock's accessible value must not require mouse movement.
    assert_eq!(wheel(&mut demo, size, LineDelta(0., 1.)), 50);
    assert_eq!(demo.game.borrow().camera, camera);
    assert!(demo.game.borrow().following);

    button(&mut demo, size, hud::PAUSE);
    assert!(!demo.game.borrow().status.paused);
    pointer(&mut demo, center);
    let zoom = demo.game.borrow().camera.zoom();
    assert_eq!(wheel(&mut demo, size, LineDelta(0., 1.)), 50);
    assert!(demo.game.borrow().camera.zoom() > zoom);
}

#[test]
fn physical_pixels_scale_with_dpi_and_leaving_the_track_resets_fractions() {
    for (size, scale, step) in [(hud::SIZE, 1., 90.), (Size::new(480, 900), 1.5, 135.)] {
        let (mut demo, center) = paused_clock(size, scale);
        let camera = demo.game.borrow().camera;
        assert!(demo.ui.focus_control(size, TIME).unwrap());
        let pixels = |y| PixelDelta(PhysicalPosition::new(0., y));
        pointer(&mut demo, center);
        demo.update(size, Duration::ZERO).unwrap();
        assert_eq!(demo.ui.input_state().unwrap().hovered(), Some(TIME));
        assert_eq!(wheel(&mut demo, size, pixels(1. - step)), 48);

        // No wheel event while outside. Re-entry starts a new gesture.
        pointer(&mut demo, [1., center[1]]);
        demo.update(size, Duration::ZERO).unwrap();
        assert_ne!(demo.ui.input_state().unwrap().hovered(), Some(TIME));
        pointer(&mut demo, center);
        assert_eq!(wheel(&mut demo, size, pixels(1. - step)), 48);
        assert_eq!(wheel(&mut demo, size, pixels(-1.)), 47);
        assert_eq!(demo.game.borrow().camera, camera);
    }
}

#[test]
fn queued_press_and_live_drag_exclude_wheel_changes_without_losing_capture() {
    let size = hud::SIZE;
    let (mut demo, center) = paused_clock(size, 1.);
    let camera = demo.game.borrow().camera;
    assert!(demo.ui.focus_control(size, TIME).unwrap());
    pointer(&mut demo, center);
    demo.update(size, Duration::ZERO).unwrap();
    mouse(&mut demo, ElementState::Pressed);
    // The press and first wheel delta arrive before the same frame.
    assert_eq!(wheel(&mut demo, size, LineDelta(0., 1.)), 48);
    assert_eq!(demo.ui.input_state().unwrap().pressed(), Some(TIME));
    pointer(&mut demo, [center[0] + 24., center[1]]);
    demo.update(size, Duration::ZERO).unwrap();
    let preview = demo.game.borrow().daylight.value();
    assert!(preview > 48);
    assert_eq!(wheel(&mut demo, size, LineDelta(0., -1.)), preview);
    assert!(demo.game.borrow().daylight.dragging());
    assert_eq!(demo.ui.input_state().unwrap().pressed(), Some(TIME));
    mouse(&mut demo, ElementState::Released);
    demo.update(size, Duration::ZERO).unwrap();
    assert_eq!(demo.ui.input_state().unwrap().pressed(), None);
    let game = demo.game.borrow();
    assert!(!game.daylight.dragging());
    assert_eq!(game.daylight.value(), preview);
    assert_eq!(game.camera, camera);
}
