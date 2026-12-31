use super::*;
#[path = "arrival_tip.rs"]
mod arrival_tip;
#[path = "boundary.rs"]
mod boundary;
#[path = "clock_wheel.rs"]
mod clock_wheel;
#[path = "compact_picker.rs"]
mod compact_picker;
#[path = "concealed.rs"]
mod concealed;
#[path = "course.rs"]
mod course;
#[path = "framing.rs"]
mod framing;
#[path = "gesture.rs"]
mod gesture;
#[path = "hints.rs"]
mod hints;
#[path = "itinerary_gpu.rs"]
mod itinerary_gpu;
#[path = "lit_route.rs"]
mod lit_route;
#[path = "night.rs"]
mod night;
#[path = "order_gesture.rs"]
mod order_gesture;
#[path = "pause_layout.rs"]
mod pause_layout;
use yuyib::{
    platform::winit::{
        dpi::PhysicalPosition,
        event::{DeviceId, ElementState, MouseButton, MouseScrollDelta, TouchPhase},
    },
    render::OffscreenRenderer,
    ui::{Point, Rect, WidgetId},
    ui_render::UiClipRect,
};

fn bounds(demo: &mut Demo, size: Size, id: u64) -> Rect {
    demo.ui
        .layout_for(size)
        .unwrap()
        .bounds(WidgetId::new(id))
        .unwrap()
}

fn pointer(demo: &mut Demo, [x, y]: [f64; 2]) {
    demo.event(&WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(x, y),
    });
}

fn mouse(demo: &mut Demo, state: ElementState) {
    demo.event(&WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        state,
        button: MouseButton::Left,
    });
}

fn click(demo: &mut Demo, size: Size, cursor: [f64; 2]) {
    pointer(demo, cursor);
    mouse(demo, ElementState::Pressed);
    mouse(demo, ElementState::Released);
    demo.update(size, Duration::ZERO).unwrap();
}

fn button(demo: &mut Demo, size: Size, id: u64) {
    let area = bounds(demo, size, id);
    click(
        demo,
        size,
        [f64::from(area.origin.x) + 8., f64::from(area.origin.y) + 8.],
    );
}

fn marker(demo: &mut Demo, size: Size, cell: terrain::Cell) -> [f64; 2] {
    let bounds = demo
        .ui
        .layout_for(size)
        .unwrap()
        .bounds(model::MAP)
        .unwrap();
    let Point { x, y } = demo
        .game
        .borrow()
        .map
        .projection(bounds)
        .unwrap()
        .marker(cell)
        .unwrap();
    [f64::from(x), f64::from(y)]
}

#[test]
fn responsive_layout_keeps_all_controls_inside_and_off_the_world() {
    let mut demo = Demo::new(hud::SIZE).unwrap();
    for [w, h] in [
        [1, 1],
        [142, 140],
        [284, 344],
        [320, 620],
        [420, 680],
        [729, 512],
        [730, 490],
        [900, 619],
        [900, 620],
        [1080, 720],
        [1920, 1080],
    ] {
        let size = Size::new(w, h);
        demo.update(size, Duration::ZERO).unwrap();
        let layout = demo.ui.layout_for(size).unwrap().clone();
        let viewport = hud::viewport(size);
        let world = UiClipRect::new(Rect {
            origin: Point::new(0, 0),
            size: Size::new(viewport.width(), viewport.height()),
        });
        let mut controls = Vec::new();
        for child in demo.ui.tree().root().children() {
            let rect = layout.bounds(child.id()).unwrap();
            assert!(rect.origin.x >= 0 && rect.origin.y >= 0);
            assert!(
                rect.origin.x as u32 + rect.size.width <= w,
                "{size:?} {rect:?}"
            );
            assert!(
                rect.origin.y as u32 + rect.size.height <= h,
                "{size:?} {rect:?}"
            );
            assert_eq!(world.intersection(rect), None);
            if child.is_custom() || matches!(child.kind(), yuyib::ui::WidgetKind::Button(_)) {
                for &other in &controls {
                    assert_eq!(UiClipRect::new(other).intersection(rect), None, "{size:?}");
                }
                controls.push(rect);
            }
        }
        if w >= 284 && h >= 344 {
            assert!(layout.bounds(model::MAP).is_some());
            assert!(controls.len() >= 6);
        }
    }
}

#[test]
fn logical_hud_and_physical_viewport_share_the_same_edge_at_fractional_dpi() {
    let mut demo = Demo::new(hud::SIZE).unwrap();
    for (factor, size) in [(1.5, Size::new(1361, 906)), (1.25, Size::new(501, 799))] {
        demo.ui.change_scale(factor).unwrap();
        demo.update(size, Duration::ZERO).unwrap();
        let scale = demo.ui.scale();
        let logical = scale.logical_size(size).unwrap();
        let panel = scale.physical_rect(bounds(&mut demo, logical, 1)).unwrap();
        let view = demo.game.borrow().view;
        if panel.origin.y == 0 {
            assert_eq!(view.width(), panel.origin.x as u32);
        } else {
            assert_eq!(view.height(), panel.origin.y as u32);
        }
        let point = marker(&mut demo, logical, LIGHTS[1]).map(|v| v * factor);
        click(&mut demo, size, point);
        assert_eq!(demo.game.borrow().route.destination(), Some(LIGHTS[1]));
        demo.game.borrow_mut().command(Command::Stop);
    }
}

#[test]
fn real_ui_actions_route_pause_and_replay_at_two_window_sizes() {
    for size in [hud::SIZE, Size::new(320, 600)] {
        let mut demo = Demo::new(size).unwrap();
        let p = marker(&mut demo, size, LIGHTS[0]);
        click(&mut demo, size, p);
        assert_eq!(demo.game.borrow().route.destination(), Some(LIGHTS[0]));
        button(&mut demo, size, hud::PAUSE);
        assert!(demo.game.borrow().status.paused);
        assert!(
            !demo
                .ui
                .tree()
                .root()
                .children()
                .iter()
                .find(|widget| widget.id() == model::MAP)
                .unwrap()
                .enabled()
        );
        button(&mut demo, size, hud::PAUSE);
        finish(&mut demo.game.borrow_mut());
        demo.update(size, Duration::ZERO).unwrap();
        for i in [1, 2] {
            button(&mut demo, size, hud::VISIT + i);
            finish(&mut demo.game.borrow_mut());
            demo.update(size, Duration::ZERO).unwrap();
        }
        assert!(demo.game.borrow().status.won());
        assert!(
            !demo
                .ui
                .tree()
                .root()
                .children()
                .iter()
                .find(|widget| widget.id() == model::MAP)
                .unwrap()
                .enabled()
        );
        button(&mut demo, size, hud::REPLAY);
        assert_eq!(demo.game.borrow().route.cell(), START);
        assert_eq!(demo.game.borrow().status.lit, [false; 3]);
    }
}

#[test]
fn pause_buttons_and_hotkeys_share_a_slot_and_loading_cancels_stale_capture() {
    for size in [hud::SIZE, Size::new(320, 600)] {
        let mut demo = Demo::new(size).unwrap();
        button(&mut demo, size, hud::VISIT + 1);
        demo.update(size, STEP / 2).unwrap();
        let position = demo.game.borrow().route.position();
        button(&mut demo, size, hud::PAUSE);
        button(&mut demo, size, hud::SAVE);
        assert_eq!(
            demo.game.borrow().status.feedback,
            Some("Сохранено в памяти")
        );
        assert!(demo.tips.timer.deadline().is_some());
        button(&mut demo, size, hud::PAUSE);
        demo.update(size, STEP * 4).unwrap();
        assert_ne!(demo.game.borrow().route.position(), position);
        button(&mut demo, size, hud::PAUSE);
        button(&mut demo, size, hud::LOAD);
        assert_eq!(demo.game.borrow().route.position(), position);
        assert!(demo.game.borrow().status.paused);
        demo.game.borrow_mut().command(Command::Pause);
        demo.input
            .key(&mut demo.game.borrow_mut(), None, KeyCode::F5, false);
        demo.update(size, Duration::ZERO).unwrap();
        demo.game.borrow_mut().command(Command::Stop);
        let at = marker(&mut demo, size, LIGHTS[0]);
        pointer(&mut demo, at);
        mouse(&mut demo, ElementState::Pressed);
        demo.input
            .key(&mut demo.game.borrow_mut(), None, KeyCode::F9, false);
        assert!(demo.event(&WindowEvent::RedrawRequested));
        demo.update(size, Duration::from_secs(999)).unwrap();
        assert_eq!(demo.game.borrow().route.position(), position);
        assert!(!demo.input.held());
        mouse(&mut demo, ElementState::Released);
        demo.update(size, STEP).unwrap();
        assert_eq!(demo.game.borrow().route.destination(), Some(LIGHTS[1]));
        assert_ne!(demo.game.borrow().route.position(), position);
    }
}

#[test]
fn cancelling_a_chart_press_preserves_the_route_even_before_the_next_frame() {
    let size = hud::SIZE;
    for flushed in [false, true] {
        let mut demo = Demo::new(size).unwrap();
        button(&mut demo, size, hud::VISIT);
        let p = marker(&mut demo, size, LIGHTS[1]);
        pointer(&mut demo, p);
        mouse(&mut demo, ElementState::Pressed);
        if flushed {
            demo.update(size, Duration::ZERO).unwrap();
            assert_eq!(demo.ui.input_state().unwrap().pressed(), Some(model::MAP));
        }
        assert!(
            demo.input
                .cancel_press(&mut demo.game.borrow_mut(), &mut demo.ui)
        );
        mouse(&mut demo, ElementState::Released);
        demo.update(size, Duration::ZERO).unwrap();
        assert_eq!(demo.game.borrow().route.destination(), Some(LIGHTS[0]));
        assert!(demo.game.borrow().moving());
        mouse(&mut demo, ElementState::Pressed);
        mouse(&mut demo, ElementState::Released);
        demo.update(size, Duration::ZERO).unwrap();
        assert_eq!(demo.game.borrow().route.destination(), Some(LIGHTS[1]));
    }
}

#[test]
fn pan_zoom_and_captured_chart_drag_never_issue_unintended_orders() {
    let size = hud::SIZE;
    let mut demo = Demo::new(size).unwrap();
    let p = marker(&mut demo, size, LIGHTS[1]);
    pointer(&mut demo, p);
    mouse(&mut demo, ElementState::Pressed);
    demo.update(size, Duration::ZERO).unwrap();
    pointer(&mut demo, [700., 430.]);
    mouse(&mut demo, ElementState::Released);
    demo.update(size, Duration::ZERO).unwrap();
    assert!(!demo.game.borrow().moving());
    assert!(!demo.game.borrow().following);
    demo.game.borrow_mut().command(Command::Focus);
    let anchor = [400., 255.];
    pointer(&mut demo, anchor);
    let before = demo.game.borrow().pick(anchor);
    demo.event(&WindowEvent::MouseWheel {
        device_id: DeviceId::dummy(),
        delta: MouseScrollDelta::LineDelta(0., 2.),
        phase: TouchPhase::Moved,
    });
    assert_eq!(demo.game.borrow().pick(anchor), before);
    let camera = demo.game.borrow().camera;
    mouse(&mut demo, ElementState::Pressed);
    pointer(&mut demo, [520., 300.]);
    mouse(&mut demo, ElementState::Released);
    demo.update(size, Duration::ZERO).unwrap();
    assert_ne!(demo.game.borrow().camera, camera);
    assert!(!demo.game.borrow().moving());

    let goal = [16, 14];
    let view = hud::viewport(size);
    let screen = demo
        .game
        .borrow()
        .camera
        .camera(view)
        .world_to_screen(terrain::center(goal), [view.width(), view.height()])
        .unwrap();
    click(&mut demo, size, screen.map(f64::from));
    assert_eq!(demo.game.borrow().route.destination(), Some(goal));
    demo.event(&WindowEvent::Focused(false));
    assert!(demo.game.borrow().status.paused);
}

#[test]
fn a_zero_sized_surface_suspends_a_route_until_explicit_resume() {
    use yuyib::platform::winit::dpi::PhysicalSize;
    let size = hud::SIZE;
    let mut demo = Demo::new(size).unwrap();
    demo.update(size, Duration::ZERO).unwrap();
    button(&mut demo, size, hud::VISIT);
    assert!(demo.game.borrow().moving());
    demo.event(&WindowEvent::Resized(PhysicalSize::new(860, 540)));
    assert!(demo.game.borrow().moving());
    let before = demo.game.borrow().route.position();
    demo.event(&WindowEvent::Resized(PhysicalSize::new(0, 540)));
    demo.event(&WindowEvent::Resized(PhysicalSize::new(
        size.width,
        size.height,
    )));
    demo.update(size, Duration::from_secs(30)).unwrap();
    assert!(demo.game.borrow().status.paused);
    assert_eq!(demo.game.borrow().route.position(), before);
    button(&mut demo, size, hud::PAUSE);
    assert!(demo.game.borrow().moving());
}

pub(crate) fn capture(demo: &mut Demo, target: &mut OffscreenRenderer, name: &str) -> UiPaintStats {
    let mut stats = UiPaintStats::default();
    let image = target
        .render_and_capture_rgba8(BACKGROUND, |frame| {
            stats = demo.render(frame).unwrap();
        })
        .unwrap();
    assert!(
        image
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[0] > 230 && p[1] > 145)
    );
    if let Some(dir) = std::env::var_os("YUYIB_BEACON_CAPTURE") {
        let path = std::path::PathBuf::from(dir).join(format!("{name}.png"));
        yuyib::image::write_png_rgba8(path, image.width(), image.height(), image.pixels()).unwrap();
    }
    stats
}

#[test]
#[ignore = "requires a DX12 or Vulkan adapter"]
fn island_gpu_draws_one_persistent_chart_and_uploads_only_its_changed_area() {
    let size = hud::SIZE;
    let mut demo = Demo::new(size).unwrap();
    let mut surface = OffscreenRenderer::new(size.width, size.height).unwrap();
    let first = capture(&mut demo, &mut surface, "wide");
    assert_eq!(first.images, 2);
    assert_eq!(first.uploads, 2);
    button(&mut demo, size, hud::VISIT + 1);
    demo.delta = STEP;
    let next = capture(&mut demo, &mut surface, "route");
    assert_eq!(next.uploads, 1);
    assert!(next.uploaded_bytes > 0 && next.uploaded_bytes < terrain::cells().count() * 4);
    demo.delta = Duration::ZERO;
    assert_eq!(capture(&mut demo, &mut surface, "stationary").uploads, 0);
    button(&mut demo, size, hud::BRIDGE);
    let rerouted = capture(&mut demo, &mut surface, "detour");
    assert!(demo.game.borrow().status.raised);
    assert_eq!(rerouted.uploads, 0);
    button(&mut demo, size, hud::PAUSE);
    surface.resize(320, 600).unwrap();
    capture(&mut demo, &mut surface, "paused");
    demo.game.borrow_mut().command(Command::Pause);
    surface.resize(420, 680).unwrap();
    capture(&mut demo, &mut surface, "narrow");
    demo.game.borrow_mut().command(Command::Bridge);
    finish(&mut demo.game.borrow_mut());
    for i in [0, 2] {
        demo.game.borrow_mut().command(Command::Visit(i));
        finish(&mut demo.game.borrow_mut());
    }
    surface.resize(980, 650).unwrap();
    capture(&mut demo, &mut surface, "won");
    assert!(demo.game.borrow().status.won());
    demo.game.borrow_mut().command(Command::Replay);
    demo.ui.change_scale(1.5).unwrap();
    surface.resize(1361, 906).unwrap();
    capture(&mut demo, &mut surface, "scaled");
}

#[test]
#[ignore = "requires a Windows desktop and DX12 or Vulkan adapter"]
fn windows_hidden_surface_presents_the_running_hud() {
    use yuyib::{
        platform::{
            Window,
            winit::{
                application::ApplicationHandler,
                event_loop::{ActiveEventLoop, EventLoop},
                platform::windows::EventLoopBuilderExtWindows,
                window::WindowId,
            },
        },
        render::{RenderStatus, Renderer},
    };
    struct Probe(bool);
    impl ApplicationHandler for Probe {
        fn resumed(&mut self, events: &ActiveEventLoop) {
            let window = Window::create_hidden(
                events,
                &WindowConfig {
                    width: 832,
                    height: 580,
                    ..Default::default()
                },
            )
            .unwrap();
            let mut renderer = Renderer::new_with_options(&window, renderer_options()).unwrap();
            assert!(!renderer.color_target_format().is_srgb());
            let mut demo = Demo::new(Size::new(832, 580)).unwrap();
            demo.ui.change_scale(window.raw().scale_factor()).unwrap();
            demo.game.borrow_mut().command(Command::Visit(1));
            demo.delta = STEP;
            for frame in 0..3 {
                let result = renderer
                    .render_frame(BACKGROUND, |surface| {
                        let stats = demo.render(surface).unwrap();
                        assert!(stats.images >= 1);
                    })
                    .unwrap();
                println!(
                    "Hidden surface {frame} · {:?} · {result:?}",
                    renderer.color_target_format()
                );
                assert_eq!(result, RenderStatus::Presented);
            }
            assert_eq!(demo.game.borrow().steps, 2);
            self.0 = true;
            events.exit();
        }
        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
    }
    let events = EventLoop::builder().with_any_thread(true).build().unwrap();
    let mut probe = Probe(false);
    events.run_app(&mut probe).unwrap();
    assert!(probe.0);
}
