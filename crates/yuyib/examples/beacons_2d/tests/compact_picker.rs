use super::*;

#[test]
fn the_temporary_chart_owns_its_border_wheel_and_one_unambiguous_click() {
    for (size, dpi) in [(Size::new(203, 320), 1.), (Size::new(321, 480), 1.5)] {
        let mut demo = Demo::new(size).unwrap();
        demo.ui.change_scale(dpi).unwrap();
        let logical = demo.ui.scale().logical_size(size).unwrap();
        {
            let mut game = demo.game.borrow_mut();
            game.command(Command::Visit(0));
            game.command(Command::Append);
        }
        demo.update(size, Duration::ZERO).unwrap();
        let border = bounds(&mut demo, logical, 44);
        let edge = [
            f64::from(border.origin.x) + 1.,
            f64::from(border.origin.y) + 1.,
        ]
        .map(|p| p * dpi);
        let before = demo.game.borrow().order_key();
        click(&mut demo, size, edge);
        assert_eq!(demo.game.borrow().order_key(), before);
        let goal = marker(&mut demo, logical, LIGHTS[1]).map(|p| (p + 0.25) * dpi);
        pointer(&mut demo, goal);
        demo.update(size, Duration::ZERO).unwrap();
        let zoom = demo.game.borrow().camera.zoom();
        demo.event(&WindowEvent::MouseWheel {
            device_id: DeviceId::dummy(),
            delta: MouseScrollDelta::LineDelta(0., 2.),
            phase: TouchPhase::Moved,
        });
        demo.update(size, Duration::ZERO).unwrap();
        {
            let game = demo.game.borrow();
            assert_eq!(game.camera.zoom(), zoom);
            assert!(game.hover.is_none());
            assert!(game.status.appending);
        }
        click(&mut demo, size, goal);
        let game = demo.game.borrow();
        assert!(game.route.waypoints().eq([LIGHTS[0], LIGHTS[1]]));
        assert!(!game.status.appending);
        assert!(
            demo.ui
                .cached_layout()
                .unwrap()
                .bounds(model::MAP)
                .is_none()
        );
    }
}
