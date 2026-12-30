use std::{cell::Cell, rc::Rc};

use yuyib_input::{WinitUiAdapter, WinitUiUpdate};
use yuyib_platform::winit::{
    dpi::PhysicalPosition,
    event::{ElementState, MouseScrollDelta},
    keyboard::KeyCode,
};
use yuyib_ui::{
    Dimension, LayoutConstraints, Point, UiTree, Widget,
    components::{UniformList, button, checkbox, column, toggle},
};
use yuyib_ui_text::accessibility::accesskit::{ActionData, Rect as Bounds, Toggled};

use super::*;
use crate::{Application, ApplicationError, text_input::tests::input};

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
fn opt_in_requires_retained_input_and_the_renderers_pixel_space_before_startup() {
    assert!(!WindowsTextAccess::new("Panel").controls);
    let logical = WinitUiAdapter::new(UiDpiPolicy::LogicalPixels { scale_factor: 1.5 }).unwrap();
    for (app, reason) in [
        (Application::new(), UiAccessError::MissingUi),
        (
            Application::new().ui(ApplicationUi::new(panel())),
            UiAccessError::MissingInput,
        ),
        (
            Application::new().ui(ApplicationUi::new(panel()).with_winit_input(logical, |_| {})),
            UiAccessError::LogicalCoordinates,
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
    ui.emit_input(VIEWPORT.size).unwrap();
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
    ui.emit_input(VIEWPORT.size).unwrap();
    ui.emit_input(VIEWPORT.size).unwrap();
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
        keys: Default::default(),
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
    ui.emit_input(VIEWPORT.size).unwrap();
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
        let tree = column(WidgetId::new(0))
            .child(button(BUTTON, label, ()).with_constraints(row()))
            .build()
            .unwrap()
            .0;
        check_error(tree, UiAccessError::InvalidLabel(BUTTON));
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
