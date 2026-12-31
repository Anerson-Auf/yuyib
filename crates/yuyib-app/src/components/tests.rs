use super::*;
use std::cell::RefCell;
use std::num::NonZeroU32;
use std::time::Duration;
use yuyib_input::UiDpiPolicy;
use yuyib_platform::winit::{
    dpi::{PhysicalPosition, PhysicalSize},
    event::{DeviceId, ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    keyboard::KeyCode,
};
use yuyib_ui::{
    Dimension, LayoutConstraints, WidgetId,
    components::{ListKeys, UniformList, button, column},
};

const ROOT: WidgetId = WidgetId::new(1);
const LIST: WidgetId = WidgetId::new(2);
const VIEW: UiSize = UiSize::new(240, 96);

fn id(n: u64) -> WidgetId {
    WidgetId::new(n + 100)
}

fn adapter() -> WinitUiAdapter {
    WinitUiAdapter::new(UiDpiPolicy::PhysicalPixels).unwrap()
}

fn keys(rows: impl Iterator<Item = u64>) -> ListKeys {
    ListKeys::new(rows.map(id).collect()).unwrap()
}

fn list(
    keys: &ListKeys,
    state: &mut UiInputState,
    size: UiSize,
) -> Result<Element<WidgetId>, UiError> {
    let list = UniformList::new(LIST, keys.len(), NonZeroU32::new(24).unwrap(), size.height)?;
    Ok(column(ROOT)
        .child(list.keyed_rows(state, keys, |i, key| button(key, format!("Row {i}"), key))?))
}

fn input(ui: &mut ApplicationUi) -> &mut WinitUiAdapter {
    &mut ui.input.as_mut().unwrap().adapter
}

fn tab(ui: &mut ApplicationUi) {
    let _ = input(ui).handle_key_code(KeyCode::Tab.into(), ElementState::Pressed);
}

fn enter(ui: &mut ApplicationUi) {
    let _ = input(ui).handle_key_code(KeyCode::Enter.into(), ElementState::Pressed);
}

#[test]
fn wheel_click_and_repeated_activation_use_the_new_rows_within_one_frame() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let record = seen.clone();
    let mut keys = keys(0..100_000);
    let mut ui = ApplicationUi::from_components(adapter(), VIEW, move |command, state, size| {
        if let Some(key) = command {
            record.borrow_mut().push(key);
            // Delete the activated record. Focus moves to the next surviving key.
            keys = ListKeys::new(
                keys.as_slice()
                    .iter()
                    .copied()
                    .filter(|&id| id != key)
                    .collect(),
            )?;
        }
        list(&keys, state, size)
    })
    .unwrap();
    let _ = input(&mut ui)
        .handle_cursor_position(PhysicalPosition::new(40., 35.))
        .unwrap();
    let _ = input(&mut ui).handle_mouse_wheel(MouseScrollDelta::LineDelta(0., -50_000.));
    for event in [ElementState::Pressed, ElementState::Released] {
        let _ = input(&mut ui).handle_mouse_button(event, MouseButton::Left);
    }
    enter(&mut ui);
    ui.update_input(VIEW, Duration::ZERO).unwrap();
    assert_eq!(*seen.borrow(), [id(50_001), id(50_002)]);
    assert_eq!(ui.input_state().unwrap().focused(), Some(id(50_003)));
    assert_eq!(ui.input_state().unwrap().scroll_offset(LIST), 50_000 * 24);
    assert!(ui.cached_layout().unwrap().paint_order().len() <= 9);
}

#[test]
fn resize_or_external_edit_discards_only_stale_hit_tests() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let record = seen.clone();
    let mut ui = ApplicationUi::from_components(adapter(), VIEW, move |action, _, _| {
        if let Some(value) = action {
            record.borrow_mut().push(value);
        }
        Ok(column(ROOT)
            .child(button(id(0), "First", 1))
            .child(button(id(1), "Second", 2)))
    })
    .unwrap();
    let click = |ui: &mut ApplicationUi| {
        let _ = ui.handle_window_event(&WindowEvent::CursorMoved {
            device_id: DeviceId::dummy(),
            position: PhysicalPosition::new(4., 4.),
        });
        for state in [ElementState::Pressed, ElementState::Released] {
            let _ = ui.handle_window_event(&WindowEvent::MouseInput {
                device_id: DeviceId::dummy(),
                state,
                button: MouseButton::Left,
            });
        }
    };
    click(&mut ui);
    tab(&mut ui);
    tab(&mut ui);
    enter(&mut ui);
    let _ = ui.handle_window_event(&WindowEvent::Resized(PhysicalSize::new(210, 80)));
    let size = UiSize::new(210, 80);
    ui.update_input(size, Duration::ZERO).unwrap();
    assert_eq!(*seen.borrow(), [2]);
    click(&mut ui);
    ui.component_refresh().unwrap().request();
    click(&mut ui);
    ui.update_input(size, Duration::ZERO).unwrap();
    assert_eq!(*seen.borrow(), [2, 1]);
}

#[test]
fn failed_scroll_mount_restores_last_published_geometry_and_offset() {
    let order = keys(0..100);
    let mut ui = ApplicationUi::from_components(adapter(), VIEW, move |_, state, size| {
        let panel = list(&order, state, size)?;
        if state.scroll_offset(LIST) > 24 {
            return Err(UiError::CoordinateOverflow);
        }
        Ok(panel)
    })
    .unwrap();
    let _ = input(&mut ui)
        .handle_cursor_position(PhysicalPosition::new(16., 16.))
        .unwrap();
    for _ in 0..2 {
        let _ = input(&mut ui).handle_mouse_wheel(MouseScrollDelta::LineDelta(0., -1.));
    }
    assert!(matches!(
        ui.update_input(VIEW, Duration::ZERO),
        Err(ApplicationUiError::Layout(UiError::CoordinateOverflow))
    ));
    assert_eq!(ui.input_state().unwrap().scroll_offset(LIST), 24);
    assert_eq!(
        ui.layout_for(VIEW).unwrap().bounds(id(1)).unwrap().origin.y,
        0
    );
    assert_eq!(ui.input_state().unwrap().scroll_offset(LIST), 24);
}

#[test]
fn resize_reflows_before_input_and_refresh_coalesces_external_edits() {
    let builds = Rc::new(Cell::new(0));
    let calls = builds.clone();
    let order = Rc::new(RefCell::new(keys(0..100_000)));
    let data = order.clone();
    let mut ui = ApplicationUi::from_components(adapter(), VIEW, move |_, state, size| {
        calls.set(calls.get() + 1);
        list(&data.borrow(), state, size)
    })
    .unwrap();
    for _ in 0..4 {
        tab(&mut ui);
    }
    ui.update_input(VIEW, Duration::ZERO).unwrap();
    assert_eq!(ui.input_state().unwrap().focused(), Some(id(3)));
    assert_eq!(builds.get(), 1);
    let short = UiSize::new(200, 48);
    ui.layout_for(short).unwrap();
    assert_eq!(ui.input_state().unwrap().scroll_offset(LIST), 48);
    assert_eq!(
        ui.cached_layout().unwrap().bounds(id(3)).unwrap().origin.y,
        24
    );
    let refresh = ui.component_refresh().unwrap();
    *order.borrow_mut() = keys((0..100_000).rev());
    refresh.request();
    refresh.request();
    ui.layout_for(short).unwrap();
    assert_eq!(builds.get(), 3);
    assert_eq!(ui.input_state().unwrap().focused(), Some(id(3)));
    assert!(ui.cached_layout().unwrap().bounds(id(3)).unwrap().origin.y < 48);
    ui.layout_for(UiSize::new(0, 0)).unwrap();
    ui.layout_for(VIEW).unwrap();
    assert_eq!(ui.input_state().unwrap().focused(), Some(id(3)));
    let _ = input(&mut ui)
        .handle_cursor_position(PhysicalPosition::new(10., 10.))
        .unwrap();
    ui.update_input(VIEW, Duration::ZERO).unwrap();
    assert_eq!(builds.get(), 5);
    *order.borrow_mut() = ListKeys::default();
    refresh.request();
    ui.layout_for(VIEW).unwrap();
    assert_eq!(ui.input_state().unwrap().focused(), None);
    assert_eq!(ui.input_state().unwrap().scroll_offset(LIST), 0);
}

#[test]
fn invalid_refresh_keeps_the_old_bindings_and_layout_for_retry() {
    let fail = Rc::new(Cell::new(false));
    let invalid = fail.clone();
    let seen = Rc::new(Cell::new(None));
    let command = seen.clone();
    let mut ui = ApplicationUi::from_components(adapter(), VIEW, move |action, _, _| {
        if let Some(value) = action {
            command.set(Some(value));
        }
        let mut panel = column(ROOT).child(button(id(0), "First", 1));
        if invalid.get() {
            panel = panel.child(button(id(0), "Duplicate", 2));
        }
        Ok(panel)
    })
    .unwrap();
    tab(&mut ui);
    ui.update_input(VIEW, Duration::ZERO).unwrap();
    let before = ui.tree().clone();
    let refresh = ui.component_refresh().unwrap();
    fail.set(true);
    refresh.request();
    assert!(matches!(
        ui.layout_for(VIEW),
        Err(ApplicationUiError::Layout(UiError::DuplicateWidgetId(_)))
    ));
    assert_eq!(ui.tree(), &before);
    assert!(ui.cached_layout().is_some());
    assert_eq!(ui.input_state().unwrap().focused(), Some(id(0)));
    assert!(ui.components_dirty());
    fail.set(false);
    enter(&mut ui);
    ui.update_input(VIEW, Duration::ZERO).unwrap();
    assert_eq!(seen.get(), Some(1));
    assert!(!ui.components_dirty());
    let plain = column(ROOT)
        .child(button(id(0), "Plain", ()))
        .build()
        .unwrap()
        .0;
    ui.replace_tree(plain.clone());
    refresh.request();
    assert!(ui.component_refresh().is_none());
    tab(&mut ui);
    enter(&mut ui);
    seen.set(None);
    ui.update_input(VIEW, Duration::ZERO).unwrap();
    assert_eq!(ui.tree(), &plain);
    assert_eq!(seen.get(), None);
}

#[test]
fn repeated_toggle_uses_fresh_bindings_while_raw_batches_stay_batched() {
    use yuyib_ui::components::checkbox;
    let seen = Rc::new(RefCell::new(Vec::new()));
    let record = seen.clone();
    let mut ui =
        ApplicationUi::from_components(adapter(), VIEW, move |action: Option<bool>, _, _| {
            if let Some(value) = action {
                record.borrow_mut().push(value);
            }
            Ok(column(ROOT).child(
                checkbox(id(0), "Grid", action.unwrap_or_default(), |value| value)
                    .with_constraints(LayoutConstraints::auto().with_width(Dimension::Fill)),
            ))
        })
        .unwrap();
    tab(&mut ui);
    enter(&mut ui);
    enter(&mut ui);
    ui.update_input(VIEW, Duration::ZERO).unwrap();
    assert_eq!(*seen.borrow(), [true, false]);

    let count = Rc::new(Cell::new(0));
    let hit = count.clone();
    let mut raw = ApplicationUi::new(ui.tree().clone()).with_rebuilding_input(
        adapter(),
        move |events, _, _| {
            assert_eq!(events.len(), 3);
            hit.set(hit.get() + 1);
            Ok(None)
        },
    );
    tab(&mut raw);
    enter(&mut raw);
    enter(&mut raw);
    raw.update_input(VIEW, Duration::ZERO).unwrap();
    raw.layout_for(UiSize::new(300, 160)).unwrap();
    assert_eq!(count.get(), 1);
}
