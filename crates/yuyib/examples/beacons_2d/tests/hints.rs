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
        &mut demo.game.borrow_mut(),
        deadline - Duration::from_millis(1),
    );
    assert!(demo.tips.visible().is_none());
    assert_eq!(demo.tips.timer.deadline(), Some(deadline));
    demo.tips
        .update(&demo.ui, &mut demo.game.borrow_mut(), deadline);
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
    assert!(demo.game.borrow().preview_outcome().is_none());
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
        Some(model::MAP),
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
    assert_eq!(demo.game.borrow().preview_goal(), Some([16, 14]));
    assert!(
        demo.tips
            .visible()
            .unwrap()
            .text
            .ends_with("\n1 шаг  ·  0,2 с")
    );
    demo.event(&WindowEvent::Focused(false));
    assert!(demo.tips.visible().is_none());
    demo.update(hud::SIZE, Duration::ZERO).unwrap();
    assert_eq!(demo.tips.timer.deadline(), None);
    assert!(demo.game.borrow().preview_outcome().is_none());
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
        let (heading, detail) = tip.text.split_once('\n').unwrap();
        assert_eq!(heading, "Тихая заводь  ·  3");
        assert_eq!(detail, "20 шагов  ·  2,9 с");
        let center_x = tip.anchor.origin.x + tip.anchor.size.width as i32 / 2;
        assert!((f64::from(center_x) - p[0] / factor).abs() <= 1.);
        demo.event(&WindowEvent::CursorLeft {
            device_id: DeviceId::dummy(),
        });
        assert!(demo.tips.visible().is_none());
    }
}

#[test]
fn exploring_from_both_docks_keeps_choices_visible_and_uses_the_shown_path() {
    for size in [hud::SIZE, Size::new(320, 620), Size::new(284, 344)] {
        let mut demo = Demo::new(size).unwrap();
        let origin = bounds(&mut demo, size, hud::EXPLORE).origin;
        let dock = bounds(&mut demo, size, 1);
        wait_for_tip(&mut demo, size, [origin.x + 5, origin.y + 5].map(f64::from));
        let hint = demo.tips.visible().unwrap();
        assert!(hint.text.ends_with("до границы тумана"));
        let rect = hint
            .placement
            .place(hint.anchor, Size::new(280, 56), size)
            .unwrap();
        assert_eq!(UiClipRect::new(dock).intersection(rect), None);
        let route: Vec<_> = demo.game.borrow().preview_cells().collect();
        assert!(!route.is_empty());
        button(&mut demo, size, hud::EXPLORE);
        assert!(demo.game.borrow().route.remaining().eq(route));
        assert!(
            demo.ui
                .cached_layout()
                .unwrap()
                .bounds(WidgetId::new(hud::EXPLORE))
                .is_none()
        );
        button(&mut demo, size, 32);
        assert!(!demo.game.borrow().moving());
        assert!(
            demo.ui
                .cached_layout()
                .unwrap()
                .bounds(WidgetId::new(hud::EXPLORE))
                .is_some()
        );
    }
}

fn spoken(demo: &Demo, id: WidgetId) -> &str {
    let name = demo
        .ui
        .tree()
        .root()
        .children()
        .iter()
        .find(|child| child.id() == id)
        .unwrap()
        .accessible_label()
        .unwrap();
    assert!(name.len() <= 256, "oversized UIA name: {name}");
    name
}

#[test]
fn the_spoken_chart_tracks_the_keyboard_cursor_and_never_discloses_hidden_terrain() {
    let mut demo = Demo::new(hud::SIZE).unwrap();
    let target = WidgetId::new(hud::VISIT);
    let notice = WidgetId::new(6);
    for size in [hud::SIZE, Size::new(320, 620)] {
        let cell = terrain::cells()
            .find(|&p| !demo.game.borrow().fog.is_explored(p))
            .unwrap();
        demo.game.borrow_mut().map.set_cursor(cell);
        demo.update(size, Duration::ZERO).unwrap();
        let chart = spoken(&demo, model::MAP);
        assert_eq!(
            chart,
            format!(
                "Карта острова. Не разведано. Столбец {}, строка {}. Сначала разведайте путь.",
                cell[0] + 1,
                cell[1] + 1
            )
        );
        let point = marker(&mut demo, size, LIGHTS[1]);
        wait_for_tip(&mut demo, size, point);
        assert!(spoken(&demo, model::MAP).contains("Не разведано"));
        assert!(spoken(&demo, target).contains("Идти к маяку"));
    }
    let size = hud::SIZE;
    demo.update(size, Duration::ZERO).unwrap();
    button(&mut demo, size, hud::VISIT);
    assert!(spoken(&demo, target).contains("Текущая цель"));
    assert!(spoken(&demo, model::MAP).contains(terrain::NAMES[0]));
    assert!(spoken(&demo, notice).contains(terrain::NAMES[0]));
    let first = spoken(&demo, notice).to_owned();
    demo.update(size, STEP / 3).unwrap();
    assert_eq!(spoken(&demo, notice), first);
    finish(&mut demo.game.borrow_mut());
    demo.update(size, Duration::ZERO).unwrap();
    assert!(spoken(&demo, target).contains("Маяк горит"));
    assert!(spoken(&demo, notice).contains("1 из 3"));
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
        assert_eq!(tip.text.lines().nth(1), Some("25 шагов  ·  3,7 с"));
        let suggested: Vec<_> = demo.game.borrow().preview_cells().collect();
        let placement = tip
            .placement
            .place(tip.anchor, Size::new(300, 31), logical)
            .unwrap();
        assert_eq!(UiClipRect::new(panel).intersection(placement), None);
        assert_eq!(capture(&mut demo, &mut surface, name).uploads, 0);
        click(&mut demo, size, p);
        assert!(demo.tips.visible().is_none());
        assert!(demo.game.borrow().preview_outcome().is_none());
        assert!(demo.game.borrow().route.remaining().eq(suggested));
        assert_eq!(demo.game.borrow().route.destination(), Some(LIGHTS[1]));
    }
}

#[test]
fn offscreen_course_hint_explains_the_shortcut_and_does_not_preview_an_unrelated_tile() {
    let size = hud::SIZE;
    let mut demo = Demo::new(size).unwrap();
    demo.update(size, Duration::ZERO).unwrap();
    demo.game.borrow_mut().travel(LIGHTS[1]);
    demo.update(size, Duration::ZERO).unwrap();
    let at = demo.game.borrow().indicator().unwrap().position;
    wait_for_tip(&mut demo, size, at);
    assert!(demo.tips.visible().unwrap().text.contains("·  V"));
    assert!(demo.game.borrow().hover.is_none());
    assert!(demo.game.borrow().preview_goal().is_none());
    assert_eq!(demo.game.borrow().route.destination(), Some(LIGHTS[1]));
}
