use super::*;
use yuyib::platform::winit::keyboard::PhysicalKey;

#[test]
fn replacing_an_active_route_retires_the_world_press_with_or_without_a_frame() {
    let size = hud::SIZE;
    let trail = [START[0] + 1, START[1]];
    for update_before_release in [false, true] {
        let mut demo = Demo::new(size).unwrap();
        button(&mut demo, size, hud::VISIT);
        let point = {
            let game = demo.game.borrow();
            assert_eq!(game.route.destination(), Some(LIGHTS[0]));
            let view = game.view;
            let point = game
                .camera
                .camera(view)
                .world_to_screen(terrain::center(trail), [view.width(), view.height()])
                .unwrap()
                .map(f64::from);
            assert_eq!(game.pick(point), Some(trail));
            assert!(!game.indicator_at(point));
            point
        };
        pointer(&mut demo, point);
        mouse(&mut demo, ElementState::Pressed);
        // The real key path flushes queued pointer events before dispatching Digit2.
        assert!(demo.flush_input());
        assert!(demo.input.held());
        let focused = demo.ui.input_state().unwrap().focused();
        demo.input
            .key(&mut demo.game.borrow_mut(), focused, KeyCode::Digit2, false);
        assert_eq!(demo.game.borrow().route.destination(), Some(LIGHTS[1]));
        if update_before_release {
            demo.update(size, Duration::ZERO).unwrap();
            assert!(!demo.input.held());
        }
        mouse(&mut demo, ElementState::Released);
        demo.update(size, Duration::ZERO).unwrap();
        {
            let game = demo.game.borrow();
            assert!(game.moving());
            assert_eq!(
                game.route.destination(),
                Some(LIGHTS[1]),
                "frame before release: {update_before_release}"
            );
        }

        // The very same point must still accept a new order.
        click(&mut demo, size, point);
        assert_eq!(demo.game.borrow().route.destination(), Some(trail));
    }
}

#[test]
fn focused_path_hint_includes_the_island_shortcut_only_when_its_button_is_hidden() {
    let narrow = Size::new(320, 600);
    let mut demo = Demo::new(narrow).unwrap();
    button(&mut demo, narrow, hud::VISIT);
    let path = WidgetId::new(9);
    for (width, compact) in [(320, true), (449, true), (450, false)] {
        let size = Size::new(width, 600);
        demo.update(size, Duration::ZERO).unwrap();
        assert!(demo.ui.focus_control(size, path).unwrap());
        assert!(!demo.tips.key(PhysicalKey::Code(KeyCode::Tab), false, false));
        demo.update(size, Duration::ZERO).unwrap();
        let layout = demo.ui.cached_layout().unwrap();
        assert_eq!(
            layout.visible_bounds(WidgetId::new(hud::ISLAND)).is_none(),
            compact
        );
        let tip = demo.tips.visible().unwrap();
        assert_eq!(tip.target, path);
        assert_eq!(Some(tip.anchor), layout.visible_bounds(path));
        let mut lines = tip.text.lines();
        assert_eq!(lines.next(), Some("Показать весь путь  ·  V"));
        assert_eq!(lines.next(), compact.then_some("Весь остров  ·  M"));
        assert_eq!(lines.next(), None);
    }
}
