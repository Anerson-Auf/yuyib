use std::{cell::Cell, rc::Rc, time::Duration};

use yuyib_input::{UiDpiPolicy, WinitUiAdapter, WinitUiUpdate};
use yuyib_platform::winit::{
    dpi::PhysicalPosition,
    event::{DeviceId, ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
    keyboard::KeyCode,
};
use yuyib_ui::{
    Dimension, LayoutConstraints, LayoutKind, Point, UiAction, UiScrollInertia, UiTree,
    components::{UniformList, button, checkbox, column, custom, toggle},
};
use yuyib_ui_text::accessibility::accesskit::{ActionData, Rect as Bounds, Toggled};

use super::*;
use crate::{Application, ApplicationError, text_input::tests::input};

mod slider;

const VIEWPORT: Rect = Rect {
    origin: Point::new(0, 0),
    size: Size::new(320, 240),
};
const BUTTON: WidgetId = WidgetId::new(1);
const CHECK: WidgetId = WidgetId::new(2);
const LOCKED: WidgetId = WidgetId::new(3);

fn row() -> LayoutConstraints {
    LayoutConstraints::auto()
        .with_width(Dimension::Fill)
        .with_height(Dimension::Points(24))
}

fn panel() -> UiTree {
    column(WidgetId::new(0))
        .child(button(BUTTON, "Слой", ()).with_constraints(row()))
        .child(checkbox(CHECK, "Сетка", false, |_| ()).with_constraints(row()))
        .child(
            toggle(LOCKED, "Привязка", true, |_| ())
                .with_constraints(row())
                .with_enabled(false),
        )
        .build()
        .unwrap()
        .0
}

fn adapter() -> WinitUiAdapter {
    WinitUiAdapter::new(UiDpiPolicy::PhysicalPixels).unwrap()
}

fn app(tree: UiTree) -> ApplicationUi {
    ApplicationUi::new(tree).with_winit_input(adapter(), |_| {})
}

fn snapshot(bridge: &mut Controls, ui: &mut ApplicationUi, clip: Rect) -> WindowSnapshot {
    let mut snapshot = WindowSnapshot::new("Слои").unwrap();
    bridge.append(ui, clip, &mut snapshot).unwrap();
    snapshot
}

fn request(bridge: &Controls, id: WidgetId, action: Action) -> ActionRequest {
    ActionRequest {
        target_node: bridge.visible[&id].node,
        target_tree: TreeId::ROOT,
        action,
        data: None,
    }
}

#[test]
fn opt_in_requires_retained_input_before_startup() {
    assert!(!WindowsTextAccess::new("Panel").controls);
    for (app, reason) in [
        (Application::new(), UiAccessError::MissingUi),
        (
            Application::new().ui(ApplicationUi::new(panel())),
            UiAccessError::MissingInput,
        ),
    ] {
        let result = app.run_with_accessible_ui(WindowsTextAccess::new("Panel"));
        assert!(
            matches!(result, Err(ApplicationError::Ui(ApplicationUiError::TextAccess(
            WindowsTextError::Control(error)))) if error == reason)
        );
    }
}

#[test]
fn accessible_labels_override_captions_without_extra_nodes() {
    let child = WidgetId::new(4);
    let (tree, _) = column(WidgetId::new(0))
        .child(
            button(BUTTON, "+", ())
                .with_accessible_label("Приблизить")
                .with_constraints(row()),
        )
        .child(
            checkbox(CHECK, "#", false, |_| ())
                .with_accessible_label("Сетка")
                .with_constraints(row()),
        )
        .child(
            toggle(LOCKED, "!", true, |_| ())
                .with_accessible_label("Привязка")
                .with_constraints(row())
                .with_enabled(false),
        )
        .child(Widget::label(WidgetId::new(5), "Заголовок").with_constraints(row()))
        .child(custom(WidgetId::new(6), LayoutKind::Column, ()).with_constraints(row()))
        .child(
            custom(WidgetId::new(7), LayoutKind::Column, ())
                .with_constraints(row())
                .with_accessible_label("Панель")
                .child(button(child, "Слой", ()).with_constraints(row())),
        )
        .build()
        .unwrap();
    let mut ui = app(tree);
    let mut bridge = Controls::default();
    let window = snapshot(&mut bridge, &mut ui, VIEWPORT);
    assert_eq!(window.tree().nodes.len(), 5);
    assert_eq!(bridge.visible.len(), 4);
    for (id, role, name, checked) in [
        (BUTTON, Role::Button, "Приблизить", None),
        (CHECK, Role::CheckBox, "Сетка", Some(Toggled::False)),
        (LOCKED, Role::Switch, "Привязка", Some(Toggled::True)),
        (child, Role::Button, "Слой", None),
    ] {
        let node = window.control(bridge.visible[&id].node).unwrap();
        assert_eq!(node.role(), role);
        assert_eq!(node.label(), Some(name));
        assert_eq!(node.toggled(), checked);
        assert_eq!(node.is_disabled(), id == LOCKED);
    }
}

#[test]
fn accessible_label_minimap_tracks_the_cell_and_click_matches_enter() {
    use std::cell::RefCell;
    use yuyib_ui::{
        UiBehaviorRegistry,
        components::{Minimap, MinimapAction},
    };

    let map = Rc::new(RefCell::new(Minimap::new(BUTTON, [10, 8]).unwrap()));
    let selections = Rc::new(RefCell::new(Vec::new()));
    let mut behaviors = UiBehaviorRegistry::default();
    let events = Rc::clone(&selections);
    let target = Rc::clone(&map);
    behaviors.on_event(BUTTON, move |event| {
        if let Some(action) = target.borrow_mut().handle(event) {
            events.borrow_mut().push(action);
        }
    });
    let model = Rc::clone(&map);
    let mut ui = ApplicationUi::from_components(adapter(), VIEWPORT.size, move |_, _, _| {
        let map = model.borrow();
        let [x, y] = map.cursor();
        Ok(column::<()>(WidgetId::new(0)).child(
            map.widget()
                .with_constraints(row())
                .with_accessible_label(format!("Карта, клетка {x}, {y}")),
        ))
    })
    .unwrap()
    .with_behaviors(behaviors);
    let mut bridge = Controls::default();
    let first = snapshot(&mut bridge, &mut ui, VIEWPORT);
    let click = request(&bridge, BUTTON, Action::Click);
    let focus = request(&bridge, BUTTON, Action::Focus);
    assert_eq!(first.tree().nodes.len(), 2);
    let node = first.control(click.target_node).unwrap();
    assert_eq!(node.role(), Role::Button);
    assert_eq!(node.label(), Some("Карта, клетка 0, 0"));
    assert!(node.supports_action(Action::Focus) && node.supports_action(Action::Click));
    bridge
        .dispatch(&mut ui, VIEWPORT.size, &focus, false, true)
        .unwrap();
    let focused = snapshot(&mut bridge, &mut ui, VIEWPORT);
    assert_eq!(focused.tree().focus, focus.target_node);
    assert!(selections.borrow().is_empty());

    assert!(map.borrow_mut().set_cursor([3, 5]));
    ui.component_refresh().unwrap().request();
    assert!(matches!(
        bridge.dispatch(&mut ui, VIEWPORT.size, &click, false, true),
        Err(ApplicationUiError::TextAccess(WindowsTextError::Action(
            AccessError::StaleSnapshot
        )))
    ));
    let next = snapshot(&mut bridge, &mut ui, VIEWPORT);
    assert_eq!(next.tree().focus, focus.target_node);
    assert_eq!(
        next.control(click.target_node).unwrap().label(),
        Some("Карта, клетка 3, 5")
    );
    assert_eq!(bridge.serial, 1);
    bridge
        .dispatch(&mut ui, VIEWPORT.size, &click, false, true)
        .unwrap();
    let selected = MinimapAction::Select([3, 5]);
    assert_eq!(selections.borrow().as_slice(), &[selected]);
    assert_eq!(ui.input_state().unwrap().focused(), Some(BUTTON));
    let adapter = &mut ui.input.as_mut().unwrap().adapter;
    assert_eq!(
        adapter.handle_key_code(KeyCode::Enter.into(), ElementState::Pressed),
        WinitUiUpdate::Buffered
    );
    assert!(!ui.update_input(VIEWPORT.size, Duration::ZERO).unwrap());
    assert_eq!(selections.borrow().as_slice(), &[selected, selected]);
}

#[test]
fn accessible_label_status_updates_in_place_and_rejects_input() {
    let status = WidgetId::new(4);
    let build = |name: &str| {
        column(WidgetId::new(0))
            .child(button(BUTTON, "Карта", ()).with_constraints(row()))
            .child(
                Widget::label(status, "3/5")
                    .with_constraints(row())
                    .with_accessible_label(name),
            )
            .build()
            .unwrap()
            .0
    };
    let adapter = WinitUiAdapter::new(UiDpiPolicy::LogicalPixels { scale_factor: 1.25 }).unwrap();
    let mut ui = ApplicationUi::new(build("Найдено три маяка")).with_winit_input(adapter, |_| {});
    let mut bridge = Controls::default();
    let clip = Rect {
        size: Size::new(157, 47),
        ..VIEWPORT
    };
    let first = snapshot(&mut bridge, &mut ui, clip);
    let id = bridge.visible[&status].node;
    let node = first.control(id).unwrap();
    assert_eq!(
        first.tree().nodes[0].1.children(),
        &[bridge.visible[&BUTTON].node, id]
    );
    assert_eq!(node.role(), Role::Status);
    assert_eq!(node.live(), Some(Live::Polite));
    assert_eq!(node.label(), Some("Найдено три маяка"));
    assert_eq!(node.bounds(), Some(Bounds::new(0., 30., 157., 47.)));
    assert!(!bridge.visible[&status].enabled);
    for action in [Action::Focus, Action::Click] {
        assert!(!node.supports_action(action));
        let event = request(&bridge, status, action);
        assert!(matches!(
            bridge.dispatch(&mut ui, clip.size, &event, false, true),
            Err(ApplicationUiError::TextAccess(WindowsTextError::Action(
                AccessError::WrongTarget
            )))
        ));
    }
    assert_eq!(ui.input_state().unwrap().focused(), None);
    ui.replace_tree(build("Осталось два маяка"));
    let updated = snapshot(&mut bridge, &mut ui, clip);
    assert_eq!(
        updated.control(id).unwrap().label(),
        Some("Осталось два маяка")
    );
    assert_eq!(updated.update_from(&first).nodes.len(), 2);
    assert_eq!(bridge.serial, 2);
    let clipped = snapshot(
        &mut bridge,
        &mut ui,
        Rect {
            size: Size::new(157, 30),
            ..clip
        },
    );
    assert!(clipped.control(id).is_none());
}

#[test]
fn accessible_label_custom_row_never_publishes_a_nested_status() {
    let list_id = WidgetId::new(7);
    let keys = ListKeys::new(vec![BUTTON, CHECK]).unwrap();
    let mut ui = ApplicationUi::from_components(adapter(), VIEWPORT.size, move |_, state, _| {
        let list = UniformList::new(list_id, keys.len(), NonZeroU32::new(24).unwrap(), 48)?;
        list.keyed_rows(state, &keys, |_, id| {
            let item = custom(id, LayoutKind::Column, ()).with_accessible_label("Выбрать");
            if id == BUTTON {
                item
            } else {
                item.child(
                    Widget::label(LOCKED, "2")
                        .with_accessible_label("Два")
                        .with_constraints(row()),
                )
            }
        })
    })
    .unwrap();
    let mut bridge = Controls::new(BTreeMap::from([(list_id, "Маяки".into())]));
    let tree = snapshot(&mut bridge, &mut ui, VIEWPORT);
    let group = bridge.visible[&list_id].node;
    let item = bridge.visible[&BUTTON].node;
    assert_eq!(tree.tree().nodes.len(), 3);
    assert_eq!(tree.tree().nodes[0].1.children(), &[group]);
    assert_eq!(tree.control(group).unwrap().children(), &[item]);
    assert_eq!(tree.control(item).unwrap().position_in_set(), Some(0));
    assert_eq!(tree.control(item).unwrap().label(), Some("Выбрать"));
}

#[test]
fn accessible_label_budget_applies_after_clipping_to_the_published_name() {
    let name = "я".repeat(WindowsTextAccess::MAX_CONTROL_LABEL_BYTES / 2);
    let (tree, _) = column(WidgetId::new(0))
        .child(
            button(BUTTON, "я".repeat(129), ())
                .with_accessible_label(name.as_str())
                .with_constraints(row()),
        )
        .child(
            custom(LOCKED, LayoutKind::Column, ())
                .with_accessible_label("Закрыто")
                .with_constraints(row())
                .with_enabled(false),
        )
        .child(
            Widget::label(CHECK, "Скрыто")
                .with_accessible_label(" ")
                .with_constraints(row()),
        )
        .build()
        .unwrap();
    let mut ui = app(tree);
    let mut bridge = Controls::default();
    let clip = Rect {
        size: Size::new(320, 48),
        ..VIEWPORT
    };
    let window = snapshot(&mut bridge, &mut ui, clip);
    assert_eq!(
        window
            .control(bridge.visible[&BUTTON].node)
            .unwrap()
            .label(),
        Some(name.as_str())
    );
    assert!(!bridge.visible.contains_key(&CHECK));
    for action in [Action::Click, Action::Focus] {
        let event = request(&bridge, LOCKED, action);
        assert!(
            !window
                .control(event.target_node)
                .unwrap()
                .supports_action(action)
        );
        assert!(matches!(
            bridge.dispatch(&mut ui, clip.size, &event, false, true),
            Err(ApplicationUiError::TextAccess(WindowsTextError::Action(
                AccessError::WrongTarget
            )))
        ));
    }
}

#[test]
fn a_refresh_enforces_the_mounted_budget_before_replacing_the_view() {
    let mut ui = ApplicationUi::from_components(adapter(), VIEWPORT.size, |_, _, size| {
        let mut root = column(WidgetId::new(0)).child(button(BUTTON, "Слой", ()));
        if size.width < VIEWPORT.size.width {
            root = root.children(
                (2..=WindowsTextAccess::MAX_MOUNTED_WIDGETS)
                    .map(|n| Widget::spacer(WidgetId::new(n as u64))),
            );
        }
        Ok(root)
    })
    .unwrap();
    let mut bridge = Controls::default();
    snapshot(&mut bridge, &mut ui, VIEWPORT);
    let mut clip = VIEWPORT;
    clip.size.width -= 1;
    let mut next = WindowSnapshot::new("Слои").unwrap();
    assert!(matches!(
        bridge.append(&mut ui, clip, &mut next),
        Err(ApplicationUiError::Layout(
            yuyib_ui::UiError::TooManyWidgets {
                limit: WindowsTextAccess::MAX_MOUNTED_WIDGETS
            }
        ))
    ));
    assert_eq!(ui.tree().widget_count(), 2);
    assert!(ui.cached_layout().unwrap().bounds(BUTTON).is_some());
}

#[test]
fn logical_dpi_preserves_identity_and_uses_physical_bounds_after_resize() {
    let adapter = WinitUiAdapter::new(UiDpiPolicy::LogicalPixels { scale_factor: 1.5 }).unwrap();
    let mut ui = ApplicationUi::new(panel()).with_rebuilding_input(adapter, |events, _, size| {
        assert_eq!(events[0].target(), Some(CHECK));
        assert_eq!(size, Size::new(201, 51));
        Ok(Some(panel()))
    });
    let mut bridge = Controls::default();
    let clip = Rect {
        size: Size::new(251, 63),
        ..VIEWPORT
    };
    let first = snapshot(&mut bridge, &mut ui, clip);
    let check = request(&bridge, CHECK, Action::Click);
    assert_eq!(
        first.control(check.target_node).unwrap().bounds(),
        Some(Bounds::new(0., 36., 251., 63.))
    );
    assert!(!bridge.visible.contains_key(&LOCKED));
    let focus = request(&bridge, BUTTON, Action::Focus);
    bridge
        .dispatch(&mut ui, clip.size, &focus, false, true)
        .unwrap();
    snapshot(&mut bridge, &mut ui, clip);
    assert!(ui.change_scale(1.25).unwrap());
    assert!(bridge.changed(&ui, clip.size));
    assert!(matches!(
        bridge.dispatch(&mut ui, clip.size, &check, false, true),
        Err(ApplicationUiError::TextAccess(WindowsTextError::Action(
            AccessError::StaleSnapshot
        )))
    ));
    let scaled = snapshot(&mut bridge, &mut ui, clip);
    assert_eq!(scaled.tree().focus, focus.target_node);
    assert_eq!(
        scaled.control(check.target_node).unwrap().bounds(),
        Some(Bounds::new(0., 30., 251., 60.))
    );
    let last = bridge.visible[&LOCKED].node;
    assert_eq!(
        scaled.control(last).unwrap().bounds(),
        Some(Bounds::new(0., 60., 251., 63.))
    );
    bridge
        .dispatch(&mut ui, clip.size, &check, false, true)
        .unwrap();
    assert_eq!(ui.input_state().unwrap().focused(), Some(BUTTON));
    assert_eq!(
        ui.cached_layout().unwrap().bounds(BUTTON).unwrap().size,
        Size::new(201, 24)
    );
    let smaller = Rect {
        size: Size::new(191, 55),
        ..clip
    };
    let resized = snapshot(&mut bridge, &mut ui, smaller);
    assert_eq!(
        resized.control(check.target_node).unwrap().bounds(),
        Some(Bounds::new(0., 30., 191., 55.))
    );
    assert!(resized.control(last).is_none());
    assert!(ui.change_scale(f64::MIN_POSITIVE).unwrap());
    let mut invalid = WindowSnapshot::new("Слои").unwrap();
    assert!(matches!(
        bridge.append(&mut ui, smaller, &mut invalid),
        Err(ApplicationUiError::TextAccess(WindowsTextError::Control(
            UiAccessError::LogicalCoordinates
        )))
    ));
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn accessible_rebuild_moves_the_hit_bounds_and_reuses_the_scaled_texture() {
    use crate::UiImages;
    use yuyib_render::{ClearColor, OffscreenRenderer};
    use yuyib_ui::{UiBuilder, UiImageId};

    const ICON: UiImageId = UiImageId::new(1);
    const INK: [u8; 4] = [32, 96, 182, 255];
    let panel = |moved| {
        let button = Widget::button(BUTTON, "Слой").with_constraints(row());
        let image = Widget::image(WidgetId::new(4), ICON).with_constraints(row());
        let [first, second] = if moved {
            [image, button]
        } else {
            [button, image]
        };
        UiBuilder::new(WidgetId::new(0), LayoutKind::Column)
            .child(first)
            .child(second)
            .build()
    };
    let images = UiImages::default();
    images.insert_rgba8(ICON, Size::new(1, 1), &INK).unwrap();
    let adapter = WinitUiAdapter::new(UiDpiPolicy::LogicalPixels { scale_factor: 1.5 }).unwrap();
    let mut ui = ApplicationUi::new(panel(false).unwrap())
        .with_images(images)
        .with_rebuilding_input(adapter, move |events, _, size| {
            assert_eq!(size, Size::new(64, 42));
            assert_eq!(events[0].target(), Some(BUTTON));
            panel(true).map(Some)
        });
    let clip = Rect {
        size: Size::new(95, 63),
        ..VIEWPORT
    };
    let mut gpu = OffscreenRenderer::new(95, 63).unwrap();
    let mut bridge = Controls::default();
    let first = snapshot(&mut bridge, &mut ui, clip);
    let click = request(&bridge, BUTTON, Action::Click);
    let mut verify = |ui: &mut ApplicationUi, tree: &WindowSnapshot, top, bottom, uploads| {
        let bounds = tree.control(click.target_node).unwrap().bounds().unwrap();
        assert_eq!(bounds, Bounds::new(0., top, 95., bottom));
        let frame = gpu
            .render_and_capture_rgba8(ClearColor::default(), |frame| {
                let stats = ui.render_to_frame(frame).unwrap();
                assert_eq!((stats.images, stats.uploads), (1, uploads));
            })
            .unwrap();
        for (i, &pixel) in frame.pixels().as_chunks::<4>().0.iter().enumerate() {
            assert_eq!(pixel == INK, !(top..bottom).contains(&((i / 95) as f64)));
        }
    };
    verify(&mut ui, &first, 0., 36., 1);
    bridge
        .dispatch(&mut ui, clip.size, &click, false, true)
        .unwrap();
    let moved = snapshot(&mut bridge, &mut ui, clip);
    verify(&mut ui, &moved, 36., 63., 0);
}

#[test]
fn native_and_assistive_input_use_the_same_action_map_and_preserve_focus() {
    use yuyib_ui::{ColorToken, WidgetStyle};

    let view = |checked| {
        let fill = if checked {
            ColorToken::Accent
        } else {
            ColorToken::SurfaceMuted
        };
        column(WidgetId::new(0))
            .child(button(BUTTON, "Слой", None).with_constraints(row()))
            .child(
                checkbox(CHECK, "Сетка", checked, Some)
                    .with_style(WidgetStyle::default().with_background(fill))
                    .with_constraints(row()),
            )
            .build()
    };
    let mut bridge = Controls::default();
    let (tree, mut actions) = view(false).unwrap();
    let calls = Rc::new(Cell::new(0));
    let seen = calls.clone();
    let mut ui =
        ApplicationUi::new(tree).with_rebuilding_input(adapter(), move |events, _, size| {
            assert_eq!(size, VIEWPORT.size);
            let Some(command) = events.iter().find_map(|event| actions.resolve(event)) else {
                return Ok(None);
            };
            seen.set(seen.get() + 1);
            let Some(value) = command else {
                return Ok(None);
            };
            let (tree, bindings) = view(value)?;
            actions = bindings;
            Ok(Some(tree))
        });
    let old = snapshot(&mut bridge, &mut ui, VIEWPORT);
    let before = ui.extract_draw_list(VIEWPORT.size).unwrap();
    let check = request(&bridge, CHECK, Action::Click);
    let focus = request(&bridge, BUTTON, Action::Focus);
    assert_eq!(
        old.control(check.target_node).unwrap().toggled(),
        Some(Toggled::False)
    );
    assert_eq!(
        old.control(focus.target_node).unwrap().author_id(),
        Some("ui:0000000000000001")
    );
    for (hidden, has_focus) in [(true, false), (true, true), (false, false)] {
        assert!(
            bridge
                .dispatch(&mut ui, VIEWPORT.size, &focus, hidden, has_focus)
                .is_err()
        );
    }
    bridge
        .dispatch(&mut ui, VIEWPORT.size, &focus, false, true)
        .unwrap();
    let focused = snapshot(&mut bridge, &mut ui, VIEWPORT);
    let outline = ui.extract_draw_list(VIEWPORT.size).unwrap();
    assert!(outline.rectangles().len() > before.rectangles().len());
    assert_eq!(focused.tree().focus, focus.target_node);
    assert_eq!(calls.get(), 0);
    bridge
        .dispatch(&mut ui, VIEWPORT.size, &check, false, true)
        .unwrap();
    assert!(bridge.changed(&ui, VIEWPORT.size));
    assert!(
        bridge
            .dispatch(&mut ui, VIEWPORT.size, &check, false, true)
            .is_err()
    );
    let updated = snapshot(&mut bridge, &mut ui, VIEWPORT);
    let checked = ui.extract_draw_list(VIEWPORT.size).unwrap();
    let fill = |list: &crate::UiDrawList| {
        list.rectangles()
            .iter()
            .find(|r| r.widget == CHECK)
            .unwrap()
            .color
    };
    assert_ne!(fill(&outline), fill(&checked));
    assert_eq!(updated.tree().focus, focus.target_node);
    assert_eq!(updated.update_from(&focused).nodes.len(), 2);
    assert_eq!(
        updated.control(check.target_node).unwrap().toggled(),
        Some(Toggled::True)
    );
    let input = ui.input.as_mut().unwrap();
    for key in [KeyCode::Tab, KeyCode::Space] {
        assert_eq!(
            input
                .adapter
                .handle_key_code(key.into(), ElementState::Pressed),
            WinitUiUpdate::Buffered
        );
    }
    assert!(matches!(
        bridge.dispatch(&mut ui, VIEWPORT.size, &check, false, true),
        Err(ApplicationUiError::TextAccess(WindowsTextError::Control(
            UiAccessError::InputPending
        )))
    ));
    assert!(!ui.update_input(VIEWPORT.size, Duration::ZERO).unwrap());
    let keyboard = snapshot(&mut bridge, &mut ui, VIEWPORT);
    assert_eq!(
        fill(&ui.extract_draw_list(VIEWPORT.size).unwrap()),
        fill(&before)
    );
    assert_eq!(keyboard.tree().focus, check.target_node);
    assert_eq!(
        keyboard.control(check.target_node).unwrap().toggled(),
        Some(Toggled::False)
    );
    assert_eq!(calls.get(), 2);
}

fn flush_primary(ui: &mut ApplicationUi, state: ElementState) {
    assert!(ui.handle_window_event(&WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        state,
        button: MouseButton::Left,
    }));
    assert!(!ui.update_input(VIEWPORT.size, Duration::ZERO).unwrap());
    assert_eq!(ui.input.as_ref().unwrap().adapter.pending_len(), 0);
}

#[test]
fn pointer_capture_rejects_uia_until_a_single_native_click() {
    let calls = Rc::new(Cell::new(0));
    let seen = calls.clone();
    let mut ui = ApplicationUi::from_components(adapter(), VIEWPORT.size, move |cmd, _, _| {
        if let Some(id) = cmd {
            assert_eq!(id, BUTTON);
            seen.set(seen.get() + 1);
        }
        Ok(column(WidgetId::new(0))
            .child(button(BUTTON, "Слой", BUTTON).with_constraints(row()))
            .child(button(CHECK, "Сетка", CHECK).with_constraints(row())))
    })
    .unwrap();
    let mut bridge = Controls::default();
    assert!(ui.handle_window_event(&WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(12., 8.),
    }));
    flush_primary(&mut ui, ElementState::Pressed);
    // Publish the new pointer focus so a stale snapshot cannot mask capture.
    snapshot(&mut bridge, &mut ui, VIEWPORT);
    let down = ui.input_state().unwrap().clone();
    assert_eq!(down.pressed(), Some(BUTTON));
    assert_eq!(down.focused(), Some(BUTTON));
    let invoke = request(&bridge, BUTTON, Action::Click);
    let focus = request(&bridge, CHECK, Action::Focus);
    for event in [&invoke, &focus] {
        assert!(matches!(
            bridge.dispatch(&mut ui, VIEWPORT.size, event, false, true),
            Err(ApplicationUiError::TextAccess(WindowsTextError::Control(
                UiAccessError::InputPending
            )))
        ));
        assert_eq!(ui.input_state(), Some(&down));
        assert_eq!(calls.get(), 0);
    }
    flush_primary(&mut ui, ElementState::Released);
    assert_eq!(ui.input_state().unwrap().pressed(), None);
    assert_eq!(calls.get(), 1);
    snapshot(&mut bridge, &mut ui, VIEWPORT);
    bridge
        .dispatch(&mut ui, VIEWPORT.size, &focus, false, true)
        .unwrap();
    assert_eq!(ui.input_state().unwrap().focused(), Some(CHECK));
    assert_eq!(calls.get(), 1);
}

#[test]
fn one_native_frame_uses_one_action_map_even_if_the_first_action_removes_a_control() {
    let (tree, actions) = column(WidgetId::new(0))
        .child(button(BUTTON, "Первый", 1).with_constraints(row()))
        .child(button(CHECK, "Второй", 2).with_constraints(row()))
        .build()
        .unwrap();
    let batches = Rc::new(Cell::new(0));
    let seen = batches.clone();
    let mut ui = ApplicationUi::new(tree).with_rebuilding_input(adapter(), move |events, _, _| {
        let commands: Vec<_> = events
            .iter()
            .filter_map(|event| actions.resolve(event))
            .collect();
        assert_eq!(commands, [1, 2]);
        seen.set(seen.get() + 1);
        let (next, _) = column(WidgetId::new(0))
            .child(button(BUTTON, "Первый", 1).with_constraints(row()))
            .build()?;
        Ok(Some(next))
    });
    let keys = &mut ui.input.as_mut().unwrap().adapter;
    for key in [KeyCode::Tab, KeyCode::Enter, KeyCode::Tab, KeyCode::Enter] {
        assert_eq!(
            keys.handle_key_code(key.into(), ElementState::Pressed),
            WinitUiUpdate::Buffered
        );
    }
    assert!(!ui.update_input(VIEWPORT.size, Duration::ZERO).unwrap());
    assert!(!ui.update_input(VIEWPORT.size, Duration::ZERO).unwrap());
    assert_eq!(batches.get(), 1);
    assert!(ui.input.as_ref().unwrap().state.focused().is_none());
    assert!(ui.cached_layout().unwrap().bounds(CHECK).is_none());
}

#[test]
fn a_failed_rebuild_reports_the_original_ui_error() {
    use yuyib_ui::UiError;
    let mut ui = ApplicationUi::new(panel()).with_rebuilding_input(adapter(), |_, _, _| {
        let (tree, _) = column(BUTTON).child(button(BUTTON, "Ещё", ())).build()?;
        Ok(Some(tree))
    });
    let mut bridge = Controls::default();
    snapshot(&mut bridge, &mut ui, VIEWPORT);
    let click = request(&bridge, BUTTON, Action::Click);
    assert!(matches!(
        bridge.dispatch(&mut ui, VIEWPORT.size, &click, false, true),
        Err(ApplicationUiError::Layout(UiError::DuplicateWidgetId(
            BUTTON
        )))
    ));
    assert_eq!(ui.tree(), &panel());
}

#[test]
fn inactive_clipped_replaced_and_disabled_targets_cannot_activate() {
    let enabled = Rc::new(Cell::new(true));
    let mut ui = ApplicationUi::new(panel())
        .with_winit_input(adapter(), |_| panic!("unexpected action"))
        .with_active_flag(enabled.clone());
    let mut bridge = Controls::default();
    let old = snapshot(&mut bridge, &mut ui, VIEWPORT);
    let click = request(&bridge, BUTTON, Action::Click);
    let disabled = request(&bridge, LOCKED, Action::Click);
    let node = old.control(disabled.target_node).unwrap();
    assert!(node.is_disabled() && !node.supports_action(Action::Focus));
    assert_eq!(node.role(), Role::Switch);
    assert_eq!(node.toggled(), Some(Toggled::True));
    let mut bad = click.clone();
    bad.data = Some(ActionData::Value("x".into()));
    for request in [disabled, bad] {
        assert!(
            bridge
                .dispatch(&mut ui, VIEWPORT.size, &request, false, true)
                .is_err()
        );
    }
    let small = Rect {
        size: Size::new(150, 32),
        ..VIEWPORT
    };
    let clipped = snapshot(&mut bridge, &mut ui, small);
    assert_eq!(bridge.visible.len(), 2);
    assert_eq!(
        clipped
            .control(bridge.visible[&CHECK].node)
            .unwrap()
            .bounds(),
        Some(Bounds::new(0., 24., 150., 32.))
    );
    assert_eq!(bridge.visible[&BUTTON].node, click.target_node);
    assert!(
        bridge
            .dispatch(&mut ui, VIEWPORT.size, &click, false, true)
            .is_err()
    );
    enabled.set(false);
    assert!(
        bridge
            .dispatch(&mut ui, small.size, &click, false, true)
            .is_err()
    );
    assert_eq!(snapshot(&mut bridge, &mut ui, small).tree().nodes.len(), 1);
    enabled.set(true);
    snapshot(&mut bridge, &mut ui, VIEWPORT);
    assert!(
        bridge
            .dispatch(&mut ui, VIEWPORT.size, &click, false, true)
            .is_err()
    );
    let live = request(&bridge, BUTTON, Action::Click);
    ui.replace_tree(
        column(WidgetId::new(0))
            .child(toggle(BUTTON, "Слой", true, |_| ()).with_constraints(row()))
            .build()
            .unwrap()
            .0,
    );
    snapshot(&mut bridge, &mut ui, VIEWPORT);
    assert!(
        bridge
            .dispatch(&mut ui, VIEWPORT.size, &live, false, true)
            .is_err()
    );
    snapshot(&mut bridge, &mut ui, Rect::default());
    assert!(bridge.visible.is_empty());
}

#[test]
fn only_a_valid_focus_request_can_end_a_single_editing_session() {
    use crate::text_input::{
        TextInputResponse,
        host::{Field, Single, TextSurface},
        tests::bounds,
    };
    use std::cell::RefCell;
    use yuyib_ui_text::TextEditor;
    let field = Rc::new(RefCell::new(Field {
        input: input("Слой", Default::default(), Default::default()),
        failure: None,
    }));
    let blurs = Cell::new(0);
    let mut surface = Single {
        field: field.clone(),
        bounds: |_: Size| bounds(),
        on_response: |_: &TextEditor, response| {
            assert!(matches!(response, TextInputResponse::Blurred));
            blurs.set(blurs.get() + 1);
        },
    };
    let mut bridge = Controls::default();
    let mut ui = app(panel());
    let mut initial = surface.snapshot("Имя", VIEWPORT).unwrap();
    bridge.append(&mut ui, VIEWPORT, &mut initial).unwrap();
    let focus = request(&bridge, BUTTON, Action::Focus);
    let locked = request(&bridge, LOCKED, Action::Focus);
    let invoke = request(&bridge, BUTTON, Action::Click);
    assert!(
        bridge
            .apply(&mut ui, &mut surface, VIEWPORT.size, &locked, false, true)
            .is_err()
    );
    assert!(
        bridge
            .apply(&mut ui, &mut surface, VIEWPORT.size, &focus, true, false)
            .is_err()
    );
    bridge
        .apply(&mut ui, &mut surface, VIEWPORT.size, &invoke, false, true)
        .unwrap();
    assert_eq!(blurs.get(), 0);
    assert!(field.borrow().input.editor().is_focused());
    bridge
        .apply(&mut ui, &mut surface, VIEWPORT.size, &focus, false, true)
        .unwrap();
    let mut next = surface.snapshot("Имя", VIEWPORT).unwrap();
    bridge.append(&mut ui, VIEWPORT, &mut next).unwrap();
    assert_eq!(next.tree().focus, focus.target_node);
    assert_eq!(blurs.get(), 1);
    let editor = field.borrow();
    assert!(!editor.input.editor().is_focused());
    assert_eq!(editor.input.editor().text(), "Слой");
}

#[test]
fn mixed_snapshot_has_one_focus_and_never_activates_controls_during_preedit() {
    let mut bridge = Controls::default();
    let mut ui = app(panel());
    snapshot(&mut bridge, &mut ui, VIEWPORT);
    let focus = request(&bridge, BUTTON, Action::Focus);
    bridge
        .dispatch(&mut ui, VIEWPORT.size, &focus, false, true)
        .unwrap();
    let mut field = input("е\u{301}", Default::default(), Default::default());
    field.apply(|editor| editor.set_preedit("東京", Some((0, 6))));
    let mut preview = WindowSnapshot::from(field.access_snapshot("Имя", VIEWPORT).unwrap());
    bridge.append(&mut ui, VIEWPORT, &mut preview).unwrap();
    assert!(preview.has_text_focus() && preview.is_composing());
    assert!(ui.input.as_ref().unwrap().state.focused().is_none());
    for action in [Action::Click, Action::Focus] {
        let request = request(&bridge, CHECK, action);
        assert!(preview.control(request.target_node).unwrap().is_disabled());
        assert!(
            bridge
                .dispatch(&mut ui, VIEWPORT.size, &request, false, true)
                .is_err()
        );
    }
    assert_eq!(field.editor().display_text(), "е\u{301}東京");
    field.apply(|editor| {
        editor.cancel_preedit();
        Ok(())
    });
    let mut editing = WindowSnapshot::from(field.access_snapshot("Имя", VIEWPORT).unwrap());
    bridge.append(&mut ui, VIEWPORT, &mut editing).unwrap();
    assert!(
        editing
            .control(focus.target_node)
            .unwrap()
            .supports_action(Action::Click)
    );
}

fn list() -> UniformList {
    UniformList::new(WidgetId::new(7), 100_000, NonZeroU32::new(24).unwrap(), 240).unwrap()
}

fn rows(state: &mut UiInputState) -> UiTree {
    let list = list();
    column(WidgetId::new(0))
        .child(list.rows(state, |i| {
            button(list.row_id(&i.to_string()), format!("Слой {i}"), i)
        }))
        .build()
        .unwrap()
        .0
}

#[test]
fn pointer_capture_on_scroll_thumb_preserves_the_editor_during_uia_requests() {
    use crate::text_input::{
        host::{Field, Single, TextSurface},
        tests::bounds,
    };
    use std::cell::RefCell;
    use yuyib_ui_text::TextEditor;
    let field = Rc::new(RefCell::new(Field {
        input: input("Слой", Default::default(), Default::default()),
        failure: None,
    }));
    let responses = Cell::new(0);
    let mut surface = Single {
        field: field.clone(),
        bounds: |_: Size| bounds(),
        on_response: |_: &TextEditor, _| responses.set(responses.get() + 1),
    };
    let mut ui = app(rows(&mut UiInputState::default()));
    assert!(ui.handle_window_event(&WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(318., 4.),
    }));
    flush_primary(&mut ui, ElementState::Pressed);
    let mut bridge = Controls::default();
    let mut window = surface.snapshot("Имя", VIEWPORT).unwrap();
    bridge.append(&mut ui, VIEWPORT, &mut window).unwrap();
    let down = ui.input_state().unwrap().clone();
    assert_eq!(down.pressed(), None);
    assert_eq!(down.scroll_dragging(), Some(WidgetId::new(7)));
    for action in [Action::Focus, Action::Click] {
        let event = request(&bridge, list().row_id("0"), action);
        assert!(matches!(
            bridge.apply(&mut ui, &mut surface, VIEWPORT.size, &event, false, true),
            Err(ApplicationUiError::TextAccess(WindowsTextError::Control(
                UiAccessError::InputPending
            )))
        ));
        assert_eq!(responses.get(), 0);
        assert!(field.borrow().input.editor().is_focused());
        assert_eq!(ui.input_state(), Some(&down));
    }
    flush_primary(&mut ui, ElementState::Released);
    assert_eq!(ui.input_state().unwrap().scroll_dragging(), None);
}

#[test]
fn named_list_reflows_before_publication_and_rejects_stale_requests() {
    use std::cell::RefCell;
    use yuyib_ui::components::ListKeys;
    const LIST: WidgetId = WidgetId::new(7);
    let order = Rc::new(RefCell::new(
        ListKeys::new((100..100_100).map(WidgetId::new).collect()).unwrap(),
    ));
    let data = order.clone();
    let calls = Rc::new(Cell::new(None));
    let hit = calls.clone();
    let mut ui =
        ApplicationUi::from_components(adapter(), VIEWPORT.size, move |cmd, input, size| {
            if let Some(key) = cmd {
                hit.set(Some(key));
            }
            let keys = data.borrow();
            let list =
                UniformList::new(LIST, keys.len(), NonZeroU32::new(24).unwrap(), size.height)?;
            Ok(
                column(WidgetId::new(0)).child(list.keyed_rows(input, &keys, |_, id| {
                    button(id, format!("Слой {}", id.get()), id)
                })?),
            )
        })
        .unwrap();
    let mut bridge = Controls::new(BTreeMap::from([(LIST, "Слои".into())]));
    let first = snapshot(&mut bridge, &mut ui, VIEWPORT);
    let parent = bridge.visible[&LIST].node;
    assert_eq!(first.tree().nodes[0].1.children(), &[parent]);
    let group = first.control(parent).unwrap();
    assert_eq!(group.role(), Role::List);
    assert_eq!(group.children().len(), 10);
    assert_eq!(group.size_of_set(), Some(100_000));
    assert!(!group.supports_action(Action::Focus));
    let key = WidgetId::new(108);
    let focus = request(&bridge, key, Action::Focus);
    bridge
        .dispatch(&mut ui, VIEWPORT.size, &focus, false, true)
        .unwrap();
    let narrow = Rect {
        size: Size::new(198, 48),
        ..VIEWPORT
    };
    let short = snapshot(&mut bridge, &mut ui, narrow);
    assert_eq!(short.tree().focus, focus.target_node);
    assert_eq!(short.control(parent).unwrap().children().len(), 2);
    let row = short.control(focus.target_node).unwrap();
    assert_eq!(row.position_in_set(), Some(8));
    assert_eq!(row.bounds(), Some(Bounds::new(0., 24., 198., 48.)));
    let invoke = request(&bridge, key, Action::Click);
    let refresh = ui.component_refresh().unwrap();
    *order.borrow_mut() = ListKeys::new(
        (100_u32..100_100)
            .step_by(2)
            .rev()
            .map(|n| WidgetId::new(u64::from(n)))
            .collect(),
    )
    .unwrap();
    refresh.request();
    assert!(matches!(
        bridge.dispatch(&mut ui, narrow.size, &invoke, false, true),
        Err(ApplicationUiError::TextAccess(WindowsTextError::Action(
            AccessError::StaleSnapshot
        )))
    ));
    assert_eq!(calls.get(), None);
    let filtered = snapshot(&mut bridge, &mut ui, narrow);
    assert_eq!(filtered.tree().focus, focus.target_node);
    assert_eq!(
        filtered.control(parent).unwrap().size_of_set(),
        Some(50_000)
    );
    assert_eq!(
        filtered
            .control(focus.target_node)
            .unwrap()
            .position_in_set(),
        Some(49_995)
    );
    let current = request(&bridge, key, Action::Click);
    bridge
        .dispatch(&mut ui, narrow.size, &current, false, true)
        .unwrap();
    assert_eq!(calls.get(), Some(key));
    *order.borrow_mut() = ListKeys::default();
    refresh.request();
    let empty = snapshot(&mut bridge, &mut ui, narrow);
    assert_eq!(empty.control(parent).unwrap().size_of_set(), Some(0));
    assert!(empty.control(parent).unwrap().children().is_empty());
    assert!(empty.control(focus.target_node).is_none());
    assert_eq!(ui.input_state().unwrap().focused(), None);
    assert!(
        bridge
            .dispatch(&mut ui, narrow.size, &current, false, true)
            .is_err()
    );
}

#[test]
fn wheel_rebuilds_keep_real_keyboard_focus_but_retire_the_old_accessible_row() {
    let clip = Rect {
        size: Size::new(479, 360),
        ..VIEWPORT
    };
    let adapter = WinitUiAdapter::new(UiDpiPolicy::LogicalPixels { scale_factor: 1.5 }).unwrap();
    let invoked = Rc::new(Cell::new(None));
    let seen = invoked.clone();
    let mut ui = ApplicationUi::new(rows(&mut UiInputState::default()))
        .with_scroll_inertia(UiScrollInertia::default())
        .with_rebuilding_input(adapter, move |events, state, size| {
            assert_eq!(size, VIEWPORT.size);
            let mut scrolled = false;
            for action in events.iter().flat_map(|event| event.actions()) {
                match *action {
                    UiAction::Activated(id) => seen.set(Some(id)),
                    UiAction::Scrolled(_) => scrolled = true,
                    _ => {}
                }
            }
            Ok(scrolled.then(|| rows(state)))
        });
    let wheel = |lines| WindowEvent::MouseWheel {
        device_id: DeviceId::dummy(),
        delta: MouseScrollDelta::LineDelta(0., lines),
        phase: TouchPhase::Moved,
    };
    let press = |ui: &mut ApplicationUi, key: KeyCode| {
        assert_eq!(
            ui.input
                .as_mut()
                .unwrap()
                .adapter
                .handle_key_code(key.into(), ElementState::Pressed),
            WinitUiUpdate::Buffered
        );
        assert!(!ui.update_input(clip.size, Duration::ZERO).unwrap());
    };
    let mut bridge = Controls::default();
    let row = list().row_id("0");
    press(&mut ui, KeyCode::Tab);
    let initial = snapshot(&mut bridge, &mut ui, clip);
    let original = request(&bridge, row, Action::Click);
    assert_eq!(initial.tree().focus, original.target_node);
    assert!(ui.handle_window_event(&WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(48., 60.),
    }));
    assert!(ui.handle_window_event(&wheel(-2.)));
    assert!(ui.update_input(clip.size, Duration::MAX).unwrap());
    assert_eq!(
        ui.input_state().unwrap().scroll_offset(WidgetId::new(7)),
        48
    );
    let away = snapshot(&mut bridge, &mut ui, clip);
    assert!(ui.cached_layout().unwrap().bounds(row).is_none());
    assert_eq!(ui.input_state().unwrap().focused(), Some(row));
    assert_eq!(away.tree().focus, away.tree().nodes[0].0);
    assert!(away.control(original.target_node).is_none());
    let step = Duration::from_millis(90);
    assert!(ui.update_input(clip.size, step).unwrap());
    assert_eq!(
        ui.input_state().unwrap().scroll_offset(WidgetId::new(7)),
        84
    );
    let midway = snapshot(&mut bridge, &mut ui, clip);
    let top = bridge.visible[&list().row_id("3")].node;
    assert_eq!(
        midway.control(top).unwrap().bounds(),
        Some(Bounds::new(0., 0., 479., 18.))
    );
    let bottom = bridge.visible[&list().row_id("13")].node;
    assert_eq!(
        midway.control(bottom).unwrap().bounds(),
        Some(Bounds::new(0., 342., 479., 360.))
    );
    assert!(!ui.update_input(clip.size, step).unwrap());
    assert_eq!(
        ui.input_state().unwrap().scroll_offset(WidgetId::new(7)),
        96
    );
    assert!(ui.handle_window_event(&wheel(4.)));
    assert!(!ui.update_input(clip.size, step).unwrap());
    let back = snapshot(&mut bridge, &mut ui, clip);
    assert_eq!(ui.input_state().unwrap().focused(), Some(row));
    assert_eq!(back.tree().focus, bridge.visible[&row].node);
    assert_ne!(back.tree().focus, original.target_node);
    assert!(
        bridge
            .dispatch(&mut ui, clip.size, &original, false, true)
            .is_err()
    );
    assert_eq!(invoked.get(), None);
    press(&mut ui, KeyCode::Enter);
    assert_eq!(invoked.get(), Some(row));
    assert!(ui.handle_window_event(&wheel(-1.)));
    assert!(ui.update_input(clip.size, step).unwrap());
    snapshot(&mut bridge, &mut ui, clip);
    let target = list().row_id("1");
    let focus = request(&bridge, target, Action::Focus);
    bridge
        .dispatch(&mut ui, clip.size, &focus, false, true)
        .unwrap();
    assert!(!ui.update_input(clip.size, step).unwrap());
    assert_eq!(ui.input_state().unwrap().focused(), Some(target));
    assert_eq!(
        ui.input_state().unwrap().scroll_offset(WidgetId::new(7)),
        24
    );
}

#[test]
fn scroll_clips_both_edges_and_retires_offscreen_rows_in_a_hundred_thousand() {
    let mut ui = ApplicationUi::new(rows(&mut UiInputState::default())).with_rebuilding_input(
        adapter(),
        |events, state, _| {
            Ok(events
                .iter()
                .flat_map(|event| event.actions())
                .any(|a| matches!(a, yuyib_ui::UiAction::Scrolled(_)))
                .then(|| rows(state)))
        },
    );
    let mut bridge = Controls::default();
    let old = snapshot(&mut bridge, &mut ui, VIEWPORT);
    let first = request(&bridge, list().row_id("0"), Action::Click);
    assert_eq!(old.tree().nodes.len(), 11);
    assert!(!bridge.visible.contains_key(&list().row_id("10")));
    let adapter = &mut ui.input.as_mut().unwrap().adapter;
    let _ = adapter
        .handle_cursor_position(PhysicalPosition::new(32., 40.))
        .unwrap();
    assert_eq!(
        adapter.handle_mouse_wheel(MouseScrollDelta::PixelDelta(PhysicalPosition::new(
            0., -12.
        ))),
        WinitUiUpdate::Buffered
    );
    assert!(!ui.update_input(VIEWPORT.size, Duration::ZERO).unwrap());
    assert!(bridge.changed(&ui, VIEWPORT.size));
    let partial = snapshot(&mut bridge, &mut ui, VIEWPORT);
    assert_eq!(bridge.visible.len(), 11);
    let first_bounds = partial
        .control(first.target_node)
        .unwrap()
        .bounds()
        .unwrap();
    assert_eq!((first_bounds.y0, first_bounds.y1), (0., 12.));
    let last = partial
        .control(bridge.visible[&list().row_id("10")].node)
        .unwrap()
        .bounds()
        .unwrap();
    assert_eq!((last.y0, last.y1), (228., 240.));
    let state = &mut ui.input.as_mut().unwrap().state;
    assert!(list().reveal(state, 99_999));
    let next = rows(state);
    ui.replace_tree(next);
    let end = snapshot(&mut bridge, &mut ui, VIEWPORT);
    assert_eq!(end.tree().nodes.len(), 11);
    assert!(bridge.visible.contains_key(&list().row_id("99999")));
    assert!(!bridge.visible.contains_key(&list().row_id("99989")));
    assert!(
        bridge
            .dispatch(&mut ui, VIEWPORT.size, &first, false, true)
            .is_err()
    );
}

#[test]
fn invalid_labels_and_budgets_are_reported_without_replacing_live_registrations() {
    let mut bridge = Controls::default();
    let mut ui = app(panel());
    snapshot(&mut bridge, &mut ui, VIEWPORT);
    let original = bridge.visible[&BUTTON].node;
    let mut check_error = |tree, reason| {
        ui.replace_tree(tree);
        let mut next = WindowSnapshot::new("Слои").unwrap();
        let clip = Rect {
            size: Size::new(320, 8192),
            ..VIEWPORT
        };
        let err = bridge.append(&mut ui, clip, &mut next).unwrap_err();
        assert!(
            matches!(err, ApplicationUiError::TextAccess(WindowsTextError::Control(error)) if error == reason)
        );
        assert_eq!(bridge.visible[&BUTTON].node, original);
        assert_eq!(bridge.serial, 3);
    };
    for label in [" ".into(), "x\0y".into(), "я".repeat(129)] {
        let label = label.as_str();
        for widget in [
            Widget::button(BUTTON, label),
            Widget::button(BUTTON, "+").with_accessible_label(label),
            Widget::custom(BUTTON, LayoutKind::Column).with_accessible_label(label),
            Widget::label(BUTTON, "Статус").with_accessible_label(label),
        ] {
            let tree = column::<()>(WidgetId::new(0))
                .child(widget.with_constraints(row()))
                .build()
                .unwrap()
                .0;
            check_error(tree, UiAccessError::InvalidLabel(BUTTON));
        }
    }
    let tree = column(WidgetId::new(0))
        .children(
            (1..=MAX_WINDOW_CONTROLS + 1)
                .map(|n| button(WidgetId::new(n as u64), "К", ()).with_constraints(row())),
        )
        .build()
        .unwrap()
        .0;
    check_error(tree, UiAccessError::ControlLimit);
    let tree = column::<()>(WidgetId::new(0))
        .children(
            (1..=WindowsTextAccess::MAX_MOUNTED_WIDGETS)
                .map(|n| Widget::spacer(WidgetId::new(n as u64))),
        )
        .build()
        .unwrap()
        .0;
    check_error(tree, UiAccessError::TreeLimit);
    bridge.serial = i32::MAX as u32;
    bridge.visible.clear();
    ui.replace_tree(panel());
    let mut next = WindowSnapshot::new("Слои").unwrap();
    assert!(matches!(
        bridge.append(&mut ui, VIEWPORT, &mut next),
        Err(ApplicationUiError::TextAccess(WindowsTextError::Control(
            UiAccessError::IdentityExhausted
        )))
    ));
}

#[test]
#[ignore = "release measurement of retained virtual rows, layout and accessibility delta"]
fn control_update_cost() {
    use std::{hint::black_box, time::Instant};
    let mut bridge = Controls::default();
    let mut ui = app(rows(&mut UiInputState::default()));
    let mut current = snapshot(&mut bridge, &mut ui, VIEWPORT);
    let rounds = 1000;
    let start = Instant::now();
    for i in 0..rounds {
        let state = &mut ui.input.as_mut().unwrap().state;
        assert!(list().reveal(state, if i % 2 == 0 { 99_999 } else { 0 }));
        let tree = rows(state);
        ui.replace_tree(tree);
        let next = snapshot(&mut bridge, &mut ui, VIEWPORT);
        let delta = black_box(next.update_from(&current));
        assert_eq!(delta.nodes.len(), 11);
        current = next;
    }
    println!(
        "100000 rows, 10 visible, {rounds} rebuilds with layout and delta, mean {:?}",
        start.elapsed() / rounds
    );
}
