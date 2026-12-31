use super::*;
#[cfg(windows)]
use crate::{
    hud,
    model::STEP,
    terrain::{LIGHTS, START},
};
#[cfg(windows)]
use yuyib::platform::winit::event::WindowEvent;

#[test]
fn idle_polls_never_render_and_disconnect_cancels_pending_motion() {
    let now = Instant::now();
    let mut device = Sampler::default();
    let next = now + SCANNING;
    assert_eq!(
        device.poll(now, |_| None),
        UiPoll {
            next: Some(next),
            redraw: false
        }
    );
    assert_eq!(
        device.poll(now + CONNECTED, |_| panic!("early poll")),
        UiPoll {
            next: Some(next),
            redraw: false
        }
    );
    assert!(!device.poll(next, |_| Some(Sample::default())).redraw);
    let at = next + CONNECTED;
    let input = |_| {
        Some(Sample {
            dpad: [1, 0],
            ..Default::default()
        })
    };
    assert!(device.poll(at, input).redraw);
    assert_eq!(
        device.pending,
        Some(Intent::Move {
            direction: Navigation::Right,
            paused: false,
            clock: false,
        })
    );
    assert!(!device.poll(at + CONNECTED, input).redraw);
    assert!(device.poll(at + CONNECTED * 2, |_| None).redraw);
    assert_eq!(device.pending.take(), Some(Intent::Disconnected));
    assert!(!device.poll(at + CONNECTED * 2 + SCANNING, |_| None).redraw);
    device.reset();
    assert!(
        !device
            .poll(at + Duration::from_secs(2), |drain| {
                assert!(drain, "discard events queued while unfocused");
                Some(Sample::default())
            })
            .redraw
    );
    assert_eq!(device.pending, None);
}

#[test]
fn stale_confirm_never_survives_back_or_focus_loss() {
    let mut sampler = Sampler::default();
    let now = Instant::now();
    for (i, key) in [Key::South, Key::East, Key::South].into_iter().enumerate() {
        let signal = sampler.poll(now + CONNECTED * (i as u32), |_| {
            Some(Sample {
                pressed: Some(Intent::Press(key)),
                ..Default::default()
            })
        });
        assert!(signal.redraw);
    }
    assert_eq!(sampler.pending, Some(Intent::Press(Key::East)));
    sampler.reset();
    assert_eq!(sampler.pending, None);
}

#[cfg(windows)]
fn deliver(demo: &mut Demo, action: Intent) {
    let size = demo.surface;
    demo.pad_action(action, size).unwrap();
    demo.update(size, Duration::ZERO).unwrap();
}

#[cfg(windows)]
fn press(demo: &mut Demo, key: Key) {
    let intent = button(key, &demo.ui, &demo.game.borrow());
    if let Some(intent) = intent {
        deliver(demo, intent);
    }
}

#[cfg(windows)]
fn steer(demo: &mut Demo, direction: Navigation) {
    let paused = demo.game.borrow().status.paused;
    let clock = demo.ui.input_state().and_then(|state| state.focused()) == Some(TIME);
    deliver(
        demo,
        Intent::Move {
            direction,
            paused,
            clock,
        },
    );
}

#[cfg(windows)]
fn paused_time() -> Demo {
    let mut demo = Demo::new(hud::SIZE).unwrap();
    demo.update(hud::SIZE, Duration::ZERO).unwrap();
    press(&mut demo, Key::Start);
    assert!(demo.ui.focus_control(hud::SIZE, TIME).unwrap());
    demo
}

#[cfg(windows)]
#[test]
fn time_uses_horizontal_dpad_and_stick_but_vertical_and_bumpers_traverse_controls() {
    let mut demo = paused_time();
    let mut sampler = Sampler::default();
    let now = Instant::now();
    for (at, stick, dpad, expected) in [
        (now, [0., 0.], [1, 0], 49),
        (now + CONNECTED, [-1., 0.], [0, 0], 48),
    ] {
        let poll = sampler.poll(at, |_| {
            Some(Sample {
                stick,
                dpad,
                paused: true,
                clock: true,
                ..Sample::default()
            })
        });
        assert!(poll.redraw);
        deliver(&mut demo, sampler.pending.take().unwrap());
        assert_eq!(demo.game.borrow().daylight.value(), expected);
        assert_eq!(demo.ui.input_state().unwrap().focused(), Some(TIME));
    }
    // The keyboard updated the model, with the controller direction due
    // before the next UI frame publishes its new range.
    demo.input.key(
        &mut demo.game.borrow_mut(),
        Some(TIME),
        yuyib::platform::winit::keyboard::KeyCode::Home,
        false,
    );
    steer(&mut demo, Navigation::Right);
    assert_eq!(demo.game.borrow().daylight.value(), 1);
    demo.game.borrow_mut().daylight.set_value(96);
    steer(&mut demo, Navigation::Right);
    assert_eq!(demo.ui.input_state().unwrap().focused(), Some(TIME));
    steer(&mut demo, Navigation::Up);
    assert_ne!(demo.ui.input_state().unwrap().focused(), Some(TIME));
    steer(&mut demo, Navigation::Down);
    assert_eq!(demo.ui.input_state().unwrap().focused(), Some(TIME));
    press(&mut demo, Key::RightTrigger);
    assert_ne!(demo.ui.input_state().unwrap().focused(), Some(TIME));
    press(&mut demo, Key::LeftTrigger);
    assert_eq!(demo.ui.input_state().unwrap().focused(), Some(TIME));
    assert_eq!(demo.game.borrow().daylight.value(), 96);
}

#[cfg(windows)]
#[test]
fn time_confirm_tracks_only_the_focused_slider_and_motion_cannot_cross_pause() {
    let mut demo = paused_time();
    deliver(
        &mut demo,
        Intent::Move {
            direction: Navigation::Left,
            paused: false,
            clock: false,
        },
    );
    assert_eq!(demo.game.borrow().daylight.value(), 48);
    let stale = button(Key::South, &demo.ui, &demo.game.borrow()).unwrap();
    demo.game.borrow_mut().daylight.navigate(Navigation::Right);
    deliver(&mut demo, stale);
    assert_eq!(demo.game.borrow().daylight.value(), 49);
    press(&mut demo, Key::South);
    assert_ne!(demo.game.borrow().daylight.value(), 49);

    let pause = WidgetId::new(hud::PAUSE);
    assert!(demo.ui.focus_control(hud::SIZE, pause).unwrap());
    let resume = button(Key::South, &demo.ui, &demo.game.borrow()).unwrap();
    assert!(demo.game.borrow_mut().daylight.set_value(49));
    deliver(&mut demo, resume);
    assert!(!demo.game.borrow().status.paused);
    let cursor = demo.game.borrow().map.cursor();
    deliver(
        &mut demo,
        Intent::Move {
            direction: Navigation::Right,
            paused: true,
            clock: false,
        },
    );
    assert_eq!(demo.game.borrow().map.cursor(), cursor);
}

#[cfg(windows)]
#[test]
fn time_drag_blocks_controller_and_a_hidden_slider_releases_navigation() {
    use yuyib::platform::winit::{
        dpi::PhysicalPosition,
        event::{DeviceId, ElementState, MouseButton},
    };
    let mut demo = paused_time();
    let bounds = demo.ui.cached_layout().unwrap().bounds(TIME).unwrap();
    let handle = demo
        .game
        .borrow()
        .daylight
        .projection(bounds)
        .unwrap()
        .handle();
    demo.event(&WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(f64::from(handle.x), f64::from(handle.y)),
    });
    let mouse = |state| WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        state,
        button: MouseButton::Left,
    };
    demo.event(&mouse(ElementState::Pressed));
    demo.update(hud::SIZE, Duration::ZERO).unwrap();
    assert!(demo.game.borrow().daylight.dragging());
    steer(&mut demo, Navigation::Right);
    press(&mut demo, Key::RightTrigger);
    press(&mut demo, Key::South);
    assert_eq!(demo.ui.input_state().unwrap().focused(), Some(TIME));
    assert_eq!(demo.game.borrow().daylight.value(), 48);
    demo.event(&mouse(ElementState::Released));
    demo.update(hud::SIZE, Duration::ZERO).unwrap();
    let stale = button(Key::South, &demo.ui, &demo.game.borrow()).unwrap();
    demo.update(Size::new(240, 150), Duration::ZERO).unwrap();
    assert!(
        demo.ui
            .cached_layout()
            .unwrap()
            .visible_bounds(TIME)
            .is_none()
    );
    deliver(&mut demo, stale);
    assert!(demo.game.borrow().status.paused);
    steer(&mut demo, Navigation::Right);
    assert_eq!(
        demo.ui.input_state().unwrap().focused(),
        Some(WidgetId::new(hud::PAUSE))
    );
    assert_eq!(demo.game.borrow().daylight.value(), 48);
}

#[cfg(windows)]
#[test]
fn directions_aim_the_chart_and_bumpers_reach_the_real_buttons_at_both_widths() {
    for size in [hud::SIZE, Size::new(320, 600)] {
        let mut demo = Demo::new(size).unwrap();
        demo.update(size, Duration::ZERO).unwrap();
        steer(&mut demo, Navigation::Right);
        assert_eq!(demo.game.borrow().map.cursor(), [16, 14]);
        assert!(!demo.game.borrow().moving());
        assert_eq!(demo.ui.input_state().unwrap().focused(), Some(MAP));
        assert!(demo.tips.visible().unwrap().text.contains("·  A"));
        press(&mut demo, Key::South);
        assert_eq!(demo.game.borrow().route.destination(), Some([16, 14]));
        press(&mut demo, Key::East);
        assert_eq!(demo.game.borrow().route.cell(), START);
        assert!(!demo.game.borrow().moving());
        for _ in 0..15 {
            press(&mut demo, Key::RightTrigger);
            if demo.ui.input_state().unwrap().focused() == Some(WidgetId::new(hud::VISIT)) {
                break;
            }
        }
        assert_eq!(
            demo.ui.input_state().unwrap().focused(),
            Some(WidgetId::new(hud::VISIT))
        );
        assert_eq!(demo.game.borrow().preview_goal(), Some(LIGHTS[0]));
        press(&mut demo, Key::South);
        assert_eq!(demo.game.borrow().route.destination(), Some(LIGHTS[0]));
        press(&mut demo, Key::West);
        assert!(demo.game.borrow().status.raised);
        press(&mut demo, Key::Start);
        assert!(demo.game.borrow().status.paused);
        steer(&mut demo, Navigation::Down);
        assert_ne!(demo.ui.input_state().unwrap().focused(), Some(MAP));
        press(&mut demo, Key::East);
        assert!(!demo.game.borrow().status.paused);
        deliver(&mut demo, Intent::Disconnected);
        assert!(demo.game.borrow().status.paused);
        assert!(!demo.game.borrow().pad_hints);
    }
}

#[cfg(windows)]
#[test]
fn controller_alone_can_light_every_beacon_and_start_over_on_a_narrow_screen() {
    let size = Size::new(320, 600);
    let mut demo = Demo::new(size).unwrap();
    demo.update(size, Duration::ZERO).unwrap();
    for (i, goal) in LIGHTS.into_iter().enumerate() {
        let id = WidgetId::new(hud::VISIT + i as u64);
        for _ in 0..15 {
            if demo.ui.input_state().unwrap().focused() == Some(id) {
                break;
            }
            press(&mut demo, Key::RightTrigger);
        }
        assert_eq!(demo.ui.input_state().unwrap().focused(), Some(id));
        press(&mut demo, Key::South);
        assert_eq!(demo.game.borrow().route.destination(), Some(goal));
        let steps = demo.game.borrow().route.remaining().len();
        for _ in 0..steps.div_ceil(4) {
            demo.update(size, STEP * 4).unwrap();
        }
        assert_eq!(demo.game.borrow().route.cell(), goal);
        assert!(demo.game.borrow().status.lit[i]);
    }
    assert!(demo.game.borrow().status.won());
    assert_eq!(demo.game.borrow().steps, 58);
    assert_eq!(demo.game.borrow().time, STEP * 58);
    press(&mut demo, Key::Start);
    let game = demo.game.borrow();
    assert!(game.pad_hints);
    assert_eq!(game.status.lit, [false; 3]);
    assert_eq!(game.route.cell(), START);
    assert_eq!(game.steps, 0);
}

#[cfg(windows)]
#[test]
fn controller_cannot_issue_orders_to_a_background_window() {
    let mut demo = Demo::new(hud::SIZE).unwrap();
    demo.event(&WindowEvent::Focused(false));
    press(&mut demo, Key::North);
    assert!(!demo.game.borrow().moving());
    demo.event(&WindowEvent::Focused(true));
    press(&mut demo, Key::North);
    assert!(demo.game.borrow().moving());
    demo.update(hud::SIZE, STEP).unwrap();
    demo.event(&WindowEvent::Occluded(true));
    press(&mut demo, Key::Start);
    assert!(demo.game.borrow().status.paused);
}

#[cfg(windows)]
#[test]
fn delayed_confirmation_cannot_follow_a_focus_change_or_a_new_marker() {
    let size = hud::SIZE;
    let mut demo = Demo::new(size).unwrap();
    demo.update(size, Duration::ZERO).unwrap();
    press(&mut demo, Key::Start);
    let save = WidgetId::new(hud::SAVE);
    let load = WidgetId::new(hud::LOAD);
    assert!(demo.ui.focus_control(size, save).unwrap());
    let confirmation = button(Key::South, &demo.ui, &demo.game.borrow()).unwrap();
    assert!(demo.ui.control_input(size, KeyboardInput::Tab).unwrap());
    assert_eq!(demo.ui.input_state().unwrap().focused(), Some(load));
    deliver(&mut demo, confirmation);
    assert!(demo.game.borrow().status.feedback.is_none());
    assert!(demo.game.borrow().request.is_none());
    press(&mut demo, Key::Start);
    steer(&mut demo, Navigation::Right);
    let confirmation = button(Key::South, &demo.ui, &demo.game.borrow()).unwrap();
    demo.game.borrow_mut().map.navigate(Navigation::Left);
    deliver(&mut demo, confirmation);
    assert!(!demo.game.borrow().moving());
    assert_eq!(demo.game.borrow().map.cursor(), START);
}

#[cfg(windows)]
#[test]
fn input_switches_keep_hover_and_pause_the_gamepad_route_on_device_loss() {
    use yuyib::platform::winit::{
        dpi::{PhysicalPosition, PhysicalSize},
        event::DeviceId,
    };
    let size = hud::SIZE;
    let mut demo = Demo::new(size).unwrap();
    demo.update(size, Duration::ZERO).unwrap();
    let pointer = |point: yuyib::ui::Point| WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(f64::from(point.x), f64::from(point.y)),
    };
    let view = demo.game.borrow().view;
    demo.event(&pointer(yuyib::ui::Point::new(
        i32::try_from(view.width() / 2).unwrap(),
        i32::try_from(view.height() / 2).unwrap(),
    )));
    demo.update(size, Duration::ZERO).unwrap();
    assert!(demo.game.borrow().hover.is_some());
    press(&mut demo, Key::LeftThumb);
    assert!(demo.game.borrow().hover.is_none());
    let map = demo.ui.cached_layout().unwrap().bounds(MAP).unwrap();
    let cell = demo
        .game
        .borrow()
        .map
        .projection(map)
        .unwrap()
        .marker(LIGHTS[1])
        .unwrap();
    demo.event(&pointer(cell));
    demo.update(size, Duration::ZERO).unwrap();
    assert_eq!(demo.game.borrow().map.hovered(), Some(LIGHTS[1]));
    steer(&mut demo, Navigation::Right);
    assert_eq!(demo.game.borrow().map.hovered(), None);
    press(&mut demo, Key::South);
    let bridge = WidgetId::new(hud::BRIDGE);
    let mut point = demo
        .ui
        .cached_layout()
        .unwrap()
        .bounds(bridge)
        .unwrap()
        .origin;
    point.x += 7;
    point.y += 7;
    demo.event(&pointer(point));
    demo.update(size, Duration::ZERO).unwrap();
    assert_eq!(demo.ui.input_state().unwrap().hovered(), Some(bridge));
    assert!(!demo.game.borrow().pad_hints);
    deliver(&mut demo, Intent::Disconnected);
    assert!(demo.game.borrow().status.paused);
    demo.event(&WindowEvent::Resized(PhysicalSize::new(0, 0)));
    assert!(!demo.pad_active());
    demo.pad_action(Intent::Press(Key::Start), size).unwrap();
    assert!(demo.game.borrow().status.paused);
}

#[cfg(windows)]
#[test]
fn refused_actions_leave_menu_navigation_available() {
    let mut demo = Demo::new(hud::SIZE).unwrap();
    demo.update(hud::SIZE, Duration::ZERO).unwrap();
    press(&mut demo, Key::Start);
    let mut sample = Sampler::default();
    let read = |_| {
        Some(Sample {
            pressed: button(Key::North, &demo.ui, &demo.game.borrow()),
            dpad: [0, 1],
            paused: demo.game.borrow().status.paused,
            ..Sample::default()
        })
    };
    assert!(sample.poll(Instant::now(), read).redraw);
    assert_eq!(
        sample.pending,
        Some(Intent::Move {
            direction: Navigation::Down,
            paused: true,
            clock: false,
        })
    );
}

#[cfg(windows)]
#[test]
#[ignore = "requires a DX12 or Vulkan adapter"]
fn controller_hints_and_pause_fit_the_dashboard_without_a_device() {
    use crate::tests::surface::capture;
    use yuyib::render::OffscreenRenderer;
    let mut surface = OffscreenRenderer::new(hud::SIZE.width, hud::SIZE.height).unwrap();
    for (name, size, factor) in [
        ("pad-wide", hud::SIZE, 1.),
        ("pad-slim", Size::new(730, 490), 1.),
        ("pad-small", Size::new(480, 900), 1.5),
    ] {
        surface.resize(size.width, size.height).unwrap();
        let mut demo = Demo::new(size).unwrap();
        demo.ui.change_scale(factor).unwrap();
        demo.update(size, Duration::ZERO).unwrap();
        steer(&mut demo, Navigation::Right);
        for _ in 0..15 {
            press(&mut demo, Key::RightTrigger);
            if demo.ui.input_state().unwrap().focused() == Some(WidgetId::new(hud::EXPLORE)) {
                break;
            }
        }
        let tip = demo.tips.visible().unwrap();
        assert_eq!(tip.target, WidgetId::new(hud::EXPLORE));
        assert!(tip.text.contains("·  Y"));
        assert!(tip.text.ends_with("до границы тумана"));
        capture(&mut demo, &mut surface, name);
        press(&mut demo, Key::Start);
        assert!(demo.game.borrow().status.paused);
        let id = WidgetId::new(hud::SAVE);
        assert!(demo.ui.focus_control(size, id).unwrap());
        capture(&mut demo, &mut surface, &format!("{name}-pause"));
    }
}

#[cfg(windows)]
#[test]
fn right_stick_frames_the_trip_while_select_and_left_stick_keep_their_roles() {
    let size = hud::SIZE;
    let mut demo = Demo::new(size).unwrap();
    demo.update(size, Duration::ZERO).unwrap();
    let home = demo.game.borrow().camera;
    press(&mut demo, Key::RightThumb);
    assert_eq!(demo.game.borrow().camera, home);
    demo.game.borrow_mut().travel([27, 14]);
    demo.update(size, STEP).unwrap();
    let saved = demo.game.borrow().checkpoint().unwrap();
    press(&mut demo, Key::RightThumb);
    let framed = demo.game.borrow().camera;
    assert!(!demo.game.borrow().following);
    assert!(framed.zoom() > 1.);
    assert!(demo.game.borrow().indicator().is_none());
    press(&mut demo, Key::Select);
    assert_eq!(demo.game.borrow().camera.zoom(), 1.);
    press(&mut demo, Key::LeftThumb);
    assert!(demo.game.borrow().following);
    assert_eq!(demo.game.borrow().checkpoint().unwrap(), saved);
    assert!(demo.ui.focus_control(size, WidgetId::new(9)).unwrap());
    let old = button(Key::South, &demo.ui, &demo.game.borrow()).unwrap();
    demo.game.borrow_mut().command(Command::Stop);
    demo.update(size, Duration::ZERO).unwrap();
    let stopped = demo.game.borrow().camera;
    deliver(&mut demo, old);
    assert_eq!(
        demo.game.borrow().camera,
        stopped,
        "A belonged to the old route, not the new overview"
    );
}

#[cfg(windows)]
#[test]
fn old_stick_press_cannot_frame_a_new_trip_chosen_after_polling() {
    let size = hud::SIZE;
    let mut demo = Demo::new(size).unwrap();
    demo.update(size, Duration::ZERO).unwrap();
    demo.game.borrow_mut().command(Command::Visit(0));
    demo.update(size, Duration::ZERO).unwrap();
    let pending = button(Key::RightThumb, &demo.ui, &demo.game.borrow()).unwrap();
    demo.game.borrow_mut().command(Command::Visit(1));
    demo.update(size, Duration::ZERO).unwrap();
    let home = demo.game.borrow().camera;
    deliver(&mut demo, pending);
    let game = demo.game.borrow();
    assert!(game.following);
    assert_eq!(game.camera, home);
    assert_eq!(game.status.target, Some(LIGHTS[1]));
}

#[cfg(windows)]
#[test]
fn a_delayed_direction_cannot_enter_or_leave_the_clock_on_new_focus() {
    let mut demo = paused_time();
    let pending = |clock| Intent::Move {
        direction: Navigation::Right,
        paused: true,
        clock,
    };
    deliver(&mut demo, pending(false));
    assert_eq!(demo.game.borrow().daylight.value(), 48);
    assert_eq!(demo.ui.input_state().unwrap().focused(), Some(TIME));
    let pause = WidgetId::new(hud::PAUSE);
    assert!(demo.ui.focus_control(hud::SIZE, pause).unwrap());
    deliver(&mut demo, pending(true));
    assert_eq!(demo.ui.input_state().unwrap().focused(), Some(pause));
    assert_eq!(demo.game.borrow().daylight.value(), 48);
}
