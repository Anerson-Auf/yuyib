use super::*;
use yuyib::platform::winit::keyboard::PhysicalKey;

fn wait_for_tip(demo: &mut Demo, size: Size, cursor: [f64; 2]) {
    pointer(demo, cursor);
    demo.update(size, Duration::ZERO).unwrap();
    assert!(demo.tips.visible().is_none());
    let deadline = demo
        .tips
        .timer
        .deadline()
        .expect("only this hover arms a timer");
    demo.tips.update(
        &demo.ui,
        &demo.game.borrow(),
        deadline - Duration::from_millis(1),
    );
    assert!(demo.tips.visible().is_none());
    assert_eq!(demo.tips.timer.deadline(), Some(deadline));
    demo.tips.update(&demo.ui, &demo.game.borrow(), deadline);
    assert!(demo.tips.visible().is_some());
    assert_eq!(demo.tips.timer.deadline(), None);
}

#[test]
fn delayed_control_hint_dismissal_and_pointer_capture_leave_focus_and_route_alone() {
    let size = hud::SIZE;
    let mut demo = Demo::new(size).unwrap();
    button(&mut demo, size, hud::VISIT);
    let focus = demo.ui.input_state().unwrap().focused();
    let at = bounds(&mut demo, size, hud::BRIDGE).origin;
    let point = [at.x + 5, at.y + 5].map(f64::from);
    wait_for_tip(&mut demo, size, point);
    assert!(demo.tips.visible().unwrap().text.contains("·  B"));
    assert_eq!(demo.ui.input_state().unwrap().focused(), focus);
    assert!(
        demo.tips
            .key(PhysicalKey::Code(KeyCode::Escape), false, false)
    );
    pointer(&mut demo, point);
    demo.update(size, Duration::ZERO).unwrap();
    assert!(demo.tips.timer.deadline().is_none());
    assert!(demo.tips.visible().is_none());
    assert!(demo.game.borrow().moving());
    let at = marker(&mut demo, size, LIGHTS[1]);
    wait_for_tip(&mut demo, size, at);
    mouse(&mut demo, ElementState::Pressed);
    pointer(&mut demo, [at[0] + 8., at[1]]);
    demo.update(size, Duration::ZERO).unwrap();
    assert!(demo.tips.timer.deadline().is_none() && demo.tips.visible().is_none());
    mouse(&mut demo, ElementState::Released);
    demo.update(size, Duration::ZERO).unwrap();
    assert_eq!(demo.game.borrow().route.destination(), Some(LIGHTS[0]));
}

#[test]
fn chart_tips_hide_unknown_terrain_and_keyboard_shows_the_selected_cell_immediately() {
    let mut demo = Demo::new(hud::SIZE).unwrap();
    let unknown = terrain::cells()
        .find(|&cell| !demo.game.borrow().fog.is_explored(cell))
        .unwrap();
    let here = marker(&mut demo, hud::SIZE, unknown);
    wait_for_tip(&mut demo, hud::SIZE, here);
    let tip = demo.tips.visible().unwrap();
    assert_eq!(tip.target, model::MAP);
    assert_eq!(
        tip.text,
        format!("Не разведано  ·  {}, {}", unknown[0] + 1, unknown[1] + 1)
    );
    let point = marker(&mut demo, hud::SIZE, START);
    click(&mut demo, hud::SIZE, point);
    assert_eq!(demo.ui.input_state().unwrap().focused(), Some(model::MAP));
    assert!(
        !demo
            .tips
            .key(PhysicalKey::Code(KeyCode::ArrowRight), false, false)
    );
    demo.input.key(
        &mut demo.game.borrow_mut(),
        true,
        KeyCode::ArrowRight,
        false,
    );
    demo.update(hud::SIZE, Duration::ZERO).unwrap();
    assert!(
        demo.tips
            .visible()
            .unwrap()
            .text
            .contains("17, 15  ·  Enter")
    );
    assert!(demo.tips.timer.deadline().is_none());
    demo.event(&WindowEvent::Focused(false));
    assert!(demo.tips.visible().is_none());
    demo.update(hud::SIZE, Duration::ZERO).unwrap();
    assert_eq!(demo.tips.timer.deadline(), None);
}

#[test]
fn world_tip_and_pick_share_the_same_logical_anchor_across_zoom_and_fractional_dpi() {
    let mut demo = Demo::new(hud::SIZE).unwrap();
    for factor in [1.0, 1.25, 1.5] {
        demo.tips.clear();
        demo.ui.change_scale(factor).unwrap();
        demo.game.borrow_mut().command(Command::Overview);
        demo.update(hud::SIZE, Duration::ZERO).unwrap();
        let p = {
            let g = demo.game.borrow();
            g.camera
                .camera(g.view)
                .world_to_screen(
                    terrain::center(LIGHTS[2]),
                    [g.view.width(), g.view.height()],
                )
                .unwrap()
                .map(f64::from)
        };
        wait_for_tip(&mut demo, hud::SIZE, p);
        let tip = demo.tips.visible().unwrap();
        assert_eq!(tip.text, "Тихая заводь  ·  3");
        let center_x = tip.anchor.origin.x + tip.anchor.size.width as i32 / 2;
        assert!((f64::from(center_x) - p[0] / factor).abs() <= 1.);
        demo.event(&WindowEvent::CursorLeft {
            device_id: DeviceId::dummy(),
        });
        assert!(demo.tips.visible().is_none());
    }
}

#[test]
#[ignore = "requires a DX12 or Vulkan adapter"]
fn showing_a_help_label_keeps_the_chart_resident_and_button_clickable() {
    for (name, size, factor) in [
        ("tip", hud::SIZE, 1.),
        ("tip-small", Size::new(480, 900), 1.5),
    ] {
        let mut demo = Demo::new(size).unwrap();
        demo.ui.change_scale(factor).unwrap();
        let mut surface = OffscreenRenderer::new(size.width, size.height).unwrap();
        demo.update(size, Duration::ZERO).unwrap();
        let logical = demo.ui.scale().logical_size(size).unwrap();
        let p = marker(&mut demo, logical, LIGHTS[1]).map(|x| x * factor);
        capture(&mut demo, &mut surface, "before-tip");
        wait_for_tip(&mut demo, size, p);
        let panel = bounds(&mut demo, logical, 1);
        let tip = demo.tips.visible().unwrap();
        assert!(tip.text.contains("Лисья бухта"));
        let placement = tip
            .placement
            .place(tip.anchor, Size::new(300, 31), logical)
            .unwrap();
        assert_eq!(UiClipRect::new(panel).intersection(placement), None);
        assert_eq!(capture(&mut demo, &mut surface, name).uploads, 0);
        click(&mut demo, size, p);
        assert!(demo.tips.visible().is_none());
        assert_eq!(demo.game.borrow().route.destination(), Some(LIGHTS[1]));
    }
}
