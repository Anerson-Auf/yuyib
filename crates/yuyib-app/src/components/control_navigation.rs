use super::*;
use std::{cell::RefCell, num::NonZeroU32, time::Duration};
use yuyib_input::{UiDpiPolicy, WinitUiError};
use yuyib_platform::winit::{
    dpi::PhysicalPosition,
    event::{ElementState, MouseButton},
    keyboard::{KeyCode, ModifiersState},
};
use yuyib_ui::{
    Dimension,
    KeyboardInput::{Enter, ShiftTab, Space, Tab},
    LayoutConstraints, LayoutKind, Point, UiBehaviorRegistry, UiBuilder, UiCustomEvent, Widget,
    components::{ListKeys, UniformList, button, column, toggle},
};

const VIEW: UiSize = UiSize::new(240, 48);
const ROOT: WidgetId = WidgetId::new(1);
const FIRST: WidgetId = WidgetId::new(2);
const SECOND: WidgetId = WidgetId::new(3);
const THIRD: WidgetId = WidgetId::new(4);
const LIST: WidgetId = WidgetId::new(5);

fn adapter() -> WinitUiAdapter {
    WinitUiAdapter::new(UiDpiPolicy::PhysicalPixels).unwrap()
}

fn at(x: i32) -> LayoutConstraints {
    LayoutConstraints::auto()
        .with_height(Dimension::Points(24))
        .with_width(Dimension::Points(64))
        .with_absolute_position(Point::new(x, 0))
}

#[test]
fn retained_traversal_skips_clipped_and_disabled_controls_in_both_directions() {
    let disabled = WidgetId::new(6);
    let tree = UiBuilder::new(ROOT, LayoutKind::Absolute)
        .child(Widget::button(WidgetId::new(7), "Left").with_constraints(at(-64)))
        .child(Widget::button(FIRST, "One").with_constraints(at(0)))
        .child(Widget::button(SECOND, "Two").with_constraints(at(240)))
        .child(
            Widget::button(disabled, "Off")
                .with_enabled(false)
                .with_constraints(at(72)),
        )
        .child(Widget::button(THIRD, "Three").with_constraints(at(144)))
        .child(Widget::button(WidgetId::new(8), "Right").with_constraints(at(250)))
        .build()
        .unwrap();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let mut ui = ApplicationUi::new(tree).with_winit_input(adapter(), move |event| {
        log.borrow_mut().extend_from_slice(event.actions());
    });
    assert!(!ui.control_input(VIEW, Enter).unwrap());
    assert!(ui.focus_control(VIEW, FIRST).unwrap());
    assert!(ui.focus_control(VIEW, FIRST).unwrap());
    for id in [ROOT, SECOND, disabled, LIST] {
        assert!(!ui.focus_control(VIEW, id).unwrap());
    }
    for (key, id) in [
        (Tab, THIRD),
        (ShiftTab, FIRST),
        (ShiftTab, THIRD),
        (Tab, FIRST),
    ] {
        assert!(ui.control_input(VIEW, key).unwrap());
        assert_eq!(ui.input_state().unwrap().focused(), Some(id));
    }
    assert!(ui.focus_control(UiSize::new(241, 48), SECOND).unwrap());
    // The previously focused button is now entirely outside the viewport.
    assert!(!ui.control_input(VIEW, Space).unwrap());
    assert!(!ui.control_input(VIEW, Enter).unwrap());
    assert_eq!(
        *seen.borrow(),
        [FIRST, FIRST, THIRD, FIRST, THIRD, FIRST, SECOND].map(UiAction::Focused)
    );
}

#[test]
fn rebuilding_callback_can_disable_the_current_control_before_the_next_key() {
    let panel = |enabled| {
        UiBuilder::new(ROOT, LayoutKind::Column)
            .child(Widget::button(FIRST, "Open").with_enabled(enabled))
            .build()
    };
    let mut ui = ApplicationUi::new(panel(true).unwrap()).with_rebuilding_input(
        adapter(),
        move |events, state, size| {
            assert_eq!(size, VIEW);
            assert_eq!(events.len(), 1);
            assert_eq!(state.focused(), Some(FIRST));
            match events[0].actions() {
                [UiAction::Focused(FIRST)] => Ok(None),
                [UiAction::Activated(FIRST)] => Ok(Some(panel(false)?)),
                other => panic!("unexpected actions {other:?}"),
            }
        },
    );
    assert!(ui.focus_control(VIEW, FIRST).unwrap());
    assert!(ui.control_input(VIEW, Enter).unwrap());
    assert_eq!(ui.input_state().unwrap().focused(), None);
    assert!(!ui.control_input(VIEW, Space).unwrap());
    assert!(!ui.focus_control(VIEW, FIRST).unwrap());
    assert!(!ui.control_input(VIEW, ShiftTab).unwrap());
}

#[test]
fn custom_activation_reaches_behavior_and_observer_exactly_once_per_key() {
    let tree = UiBuilder::new(ROOT, LayoutKind::Absolute)
        .child(Widget::custom(FIRST, LayoutKind::Absolute).with_constraints(at(0)))
        .build()
        .unwrap();
    let count = Rc::new(Cell::new(0));
    let calls = count.clone();
    let mut behaviors = UiBehaviorRegistry::default();
    behaviors.on_activate(FIRST, move |id| {
        assert_eq!(id, FIRST);
        calls.set(calls.get() + 1);
    });
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let mut ui = ApplicationUi::new(tree)
        .with_behaviors(behaviors)
        .with_winit_input(adapter(), move |event| {
            log.borrow_mut().extend_from_slice(event.actions());
        });
    assert!(ui.control_input(VIEW, ShiftTab).unwrap());
    for key in [Enter, Space] {
        assert!(ui.control_input(VIEW, key).unwrap());
    }
    assert_eq!(count.get(), 2);
    let custom = UiAction::Custom(UiCustomEvent::Activated(FIRST));
    assert_eq!(
        *seen.borrow(),
        [
            UiAction::Focused(FIRST),
            UiAction::Activated(FIRST),
            custom,
            UiAction::Activated(FIRST),
            custom
        ]
    );
}

#[test]
fn typed_commands_remount_with_current_bindings_and_logical_size() {
    let dpi = WinitUiAdapter::new(UiDpiPolicy::LogicalPixels { scale_factor: 1.5 }).unwrap();
    let physical = UiSize::new(241, 95);
    let logical = UiSize::new(161, 64);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let mut checked = false;
    let mut ui = ApplicationUi::from_components(dpi, VIEW, move |command, _, size| {
        log.borrow_mut().push((command, size));
        if let Some(value) = command {
            checked = value;
        }
        Ok(column(ROOT).child(toggle(FIRST, "Grid", checked, |value| value)))
    })
    .unwrap();
    assert!(ui.focus_control(physical, FIRST).unwrap());
    assert!(ui.control_input(physical, Enter).unwrap());
    assert!(ui.control_input(physical, Space).unwrap());
    assert!(ui.change_scale(2.0).unwrap());
    assert!(ui.control_input(physical, Tab).unwrap());
    assert_eq!(
        *seen.borrow(),
        [
            (None, VIEW),
            (None, logical),
            (Some(true), logical),
            (Some(false), logical),
            (None, UiSize::new(121, 48)),
        ]
    );
}

#[test]
fn inactive_empty_unattached_or_invalid_input_never_dispatches() {
    let tree = UiBuilder::new(ROOT, LayoutKind::Column)
        .child(Widget::button(FIRST, "One"))
        .build()
        .unwrap();
    let mut ui = ApplicationUi::new(tree);
    assert!(!ui.focus_control(VIEW, FIRST).unwrap());
    assert!(!ui.control_input(VIEW, Tab).unwrap());
    let active = Rc::new(Cell::new(false));
    let mut ui = ui
        .with_active_flag(active.clone())
        .with_winit_input(adapter(), |_| panic!("unexpected response"));
    assert!(!ui.focus_control(VIEW, FIRST).unwrap());
    assert!(!ui.control_input(VIEW, Tab).unwrap());
    active.set(true);
    for size in [UiSize::new(0, 48), UiSize::new(240, 0)] {
        assert!(!ui.focus_control(size, FIRST).unwrap());
        assert!(!ui.control_input(size, Tab).unwrap());
    }
    ui.input.as_mut().unwrap().pending_error = Some(WinitUiError::Ui(UiError::CoordinateOverflow));
    assert!(matches!(
        ui.control_input(VIEW, Tab),
        Err(ApplicationUiError::Input(WinitUiError::Ui(
            UiError::CoordinateOverflow
        )))
    ));
    assert_eq!(ui.input_state().unwrap().focused(), None);
}

fn rows(state: &mut UiInputState, keys: &ListKeys) -> Result<Element<WidgetId>, UiError> {
    let list = UniformList::new(LIST, keys.len(), NonZeroU32::new(24).unwrap(), VIEW.height)?;
    Ok(column(ROOT).child(list.keyed_rows(state, keys, |_, id| button(id, "Row", id))?))
}

#[test]
fn tab_reveals_overscan_and_failed_remount_restores_focus_and_offset() {
    let keys = ListKeys::new(vec![FIRST, SECOND, THIRD]).unwrap();
    let fail = Rc::new(Cell::new(true));
    let reject = fail.clone();
    let seen = Rc::new(Cell::new(None));
    let record = seen.clone();
    let mut ui = ApplicationUi::from_components(adapter(), VIEW, move |command, state, _| {
        if command.is_some() {
            record.set(command);
        }
        if reject.get() && state.scroll_offset(LIST) != 0 {
            return Err(UiError::CoordinateOverflow);
        }
        rows(state, &keys)
    })
    .unwrap();
    assert!(ui.focus_control(VIEW, SECOND).unwrap());
    let layout = ui.cached_layout().unwrap();
    assert!(layout.bounds(THIRD).is_some());
    assert!(layout.visible_bounds(THIRD).is_none());
    assert!(!ui.focus_control(VIEW, THIRD).unwrap());
    assert!(matches!(
        ui.control_input(VIEW, Tab),
        Err(ApplicationUiError::Layout(UiError::CoordinateOverflow))
    ));
    assert_eq!(ui.input_state().unwrap().focused(), Some(SECOND));
    assert_eq!(ui.input_state().unwrap().scroll_offset(LIST), 0);
    fail.set(false);
    assert!(ui.control_input(VIEW, Tab).unwrap());
    assert_eq!(ui.input_state().unwrap().focused(), Some(THIRD));
    assert_eq!(ui.input_state().unwrap().scroll_offset(LIST), 24);
    assert!(ui.cached_layout().unwrap().visible_bounds(THIRD).is_some());
    assert_eq!(seen.get(), None);
    assert!(ui.control_input(VIEW, Space).unwrap());
    assert_eq!(seen.get(), Some(THIRD));
}

#[test]
fn rejected_tab_in_either_direction_preserves_focus_window_and_bindings() {
    let keys = ListKeys::new(vec![FIRST, SECOND, THIRD]).unwrap();
    let reject_at = Rc::new(Cell::new(Some(24)));
    let reject = reject_at.clone();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let record = seen.clone();
    let mut ui = ApplicationUi::from_components(adapter(), VIEW, move |command, state, _| {
        if let Some(id) = command {
            record.borrow_mut().push(id);
        }
        if reject.get() == Some(state.scroll_offset(LIST)) {
            // THIRD disappeared, FIRST is disabled, and SECOND has a different command.
            return Ok(column(ROOT)
                .child(button(FIRST, "Unavailable", FIRST).with_enabled(false))
                .child(button(SECOND, "Replacement", THIRD)));
        }
        rows(state, &keys)
    })
    .unwrap();
    assert!(ui.focus_control(VIEW, SECOND).unwrap());
    for (key, offset) in [(Tab, 0), (ShiftTab, 24)] {
        let before = ui.input_state().unwrap().clone();
        assert_eq!(before.focused(), Some(SECOND));
        assert_eq!(before.scroll_offset(LIST), offset);
        assert!(!ui.control_input(VIEW, key).unwrap());
        assert_eq!(ui.input_state().unwrap(), &before);
        let layout = ui.cached_layout().unwrap();
        assert!(layout.bounds(LIST).is_some());
        assert!(layout.visible_bounds(SECOND).is_some());
        assert!(seen.borrow().is_empty());
        assert!(ui.control_input(VIEW, Enter).unwrap());
        assert_eq!(*seen.borrow(), [SECOND]);
        if key == Tab {
            seen.borrow_mut().clear();
            reject_at.set(None);
            assert!(ui.control_input(VIEW, Tab).unwrap());
            assert!(ui.control_input(VIEW, ShiftTab).unwrap());
            reject_at.set(Some(0));
        }
    }
}

fn queue(ui: &mut ApplicationUi, key: KeyCode) {
    let _ = ui
        .input
        .as_mut()
        .unwrap()
        .adapter
        .handle_key_code(key.into(), ElementState::Pressed);
}

#[test]
fn buffered_tab_does_not_activate_a_substitute_row_after_rejection_or_error() {
    let keys = ListKeys::new(vec![FIRST, SECOND, THIRD, WidgetId::new(6)]).unwrap();
    let filtered = ListKeys::new(vec![FIRST, SECOND, WidgetId::new(6)]).unwrap();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let record = seen.clone();
    let mut attempts = 0;
    let mut ui = ApplicationUi::from_components(adapter(), VIEW, move |command, state, _| {
        if let Some(id) = command {
            record.borrow_mut().push(id);
        }
        if state.scroll_offset(LIST) > 0 {
            attempts += 1;
            match attempts {
                // Key restoration would otherwise substitute the fourth row.
                1 => return rows(state, &filtered),
                // A reflow can keep THIRD mounted but push it back into overscan.
                2 => {
                    let list = UniformList::new(
                        LIST,
                        keys.len(),
                        NonZeroU32::new(24).unwrap(),
                        VIEW.height,
                    )?;
                    assert!(list.reveal(state, 0));
                }
                3 => return Err(UiError::CoordinateOverflow),
                _ => {}
            }
        }
        rows(state, &keys)
    })
    .unwrap();
    for key in [
        KeyCode::Tab,
        KeyCode::Tab,
        KeyCode::Tab,
        KeyCode::Enter,
        KeyCode::Space,
        KeyCode::Tab,
        KeyCode::Enter,
    ] {
        queue(&mut ui, key);
    }
    ui.update_input(VIEW, Duration::ZERO).unwrap();
    let state = ui.input_state().unwrap();
    assert_eq!(state.focused(), Some(SECOND));
    assert_eq!(state.scroll_offset(LIST), 0);
    assert_eq!(state.list_for_row(THIRD), Some(LIST));
    assert!(ui.cached_layout().unwrap().visible_bounds(SECOND).is_some());
    assert!(seen.borrow().is_empty());
    queue(&mut ui, KeyCode::Tab);
    queue(&mut ui, KeyCode::Enter);
    assert!(matches!(
        ui.update_input(VIEW, Duration::ZERO),
        Err(ApplicationUiError::Layout(UiError::CoordinateOverflow))
    ));
    ui.update_input(VIEW, Duration::ZERO).unwrap();
    assert_eq!(ui.input_state().unwrap().focused(), Some(SECOND));
    assert_eq!(ui.input_state().unwrap().scroll_offset(LIST), 0);
    assert!(seen.borrow().is_empty());
    // A later successful move and activation in one batch must still work.
    queue(&mut ui, KeyCode::Tab);
    queue(&mut ui, KeyCode::Enter);
    ui.update_input(VIEW, Duration::ZERO).unwrap();
    assert_eq!(ui.input_state().unwrap().focused(), Some(THIRD));
    assert_eq!(*seen.borrow(), [THIRD]);
}

#[test]
fn buffered_tab_and_shift_tab_only_remount_the_visible_window_and_overscan() {
    let keys = ListKeys::new((100..100_100).map(WidgetId::new).collect()).unwrap();
    let builds = Rc::new(Cell::new(0));
    let count = builds.clone();
    let mut ui = ApplicationUi::from_components(adapter(), VIEW, move |command, state, size| {
        assert!(command.is_none());
        count.set(count.get() + 1);
        let list = UniformList::new(LIST, keys.len(), NonZeroU32::new(24).unwrap(), size.height)?;
        let mut mounted = 0;
        let window = list.keyed_rows(state, &keys, |_, id| {
            mounted += 1;
            button(id, "Row", id)
        })?;
        assert!(mounted <= 4);
        Ok(column(ROOT).child(window))
    })
    .unwrap();
    for (backwards, row, offset, renders) in [
        (false, 100, 0, 1),
        (false, 101, 0, 1),
        (false, 102, 24, 2),
        (false, 103, 48, 3),
        (true, 102, 48, 3),
        (true, 101, 24, 4),
        (true, 100, 0, 5),
    ] {
        if backwards {
            let _ = ui
                .input
                .as_mut()
                .unwrap()
                .adapter
                .handle_modifiers(ModifiersState::SHIFT);
        }
        queue(&mut ui, KeyCode::Tab);
        ui.update_input(VIEW, Duration::ZERO).unwrap();
        let id = WidgetId::new(row);
        assert_eq!(ui.input_state().unwrap().focused(), Some(id));
        assert_eq!(ui.input_state().unwrap().scroll_offset(LIST), offset);
        assert!(ui.cached_layout().unwrap().visible_bounds(id).is_some());
        assert_eq!(builds.get(), renders);
    }
}

#[test]
fn removing_the_focused_key_during_refresh_does_not_activate_its_successor() {
    let keys = Rc::new(RefCell::new(
        ListKeys::new(vec![FIRST, SECOND, THIRD]).unwrap(),
    ));
    let model = keys.clone();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let record = seen.clone();
    let mut ui = ApplicationUi::from_components(adapter(), VIEW, move |command, state, _| {
        if let Some(id) = command {
            record.borrow_mut().push(id);
        }
        rows(state, &model.borrow())
    })
    .unwrap();
    assert!(ui.focus_control(VIEW, FIRST).unwrap());
    *keys.borrow_mut() = ListKeys::new(vec![SECOND, THIRD]).unwrap();
    ui.component_refresh().unwrap().request();
    assert!(!ui.control_input(VIEW, Enter).unwrap());
    assert_eq!(ui.input_state().unwrap().focused(), Some(SECOND));
    assert!(!ui.focus_control(VIEW, FIRST).unwrap());
    assert!(seen.borrow().is_empty());
    assert!(ui.control_input(VIEW, Enter).unwrap());
    assert_eq!(*seen.borrow(), [SECOND]);
}

#[test]
fn queued_input_press_and_scrollbar_capture_exclude_virtual_controls_until_release() {
    let keys = ListKeys::new(vec![FIRST, SECOND, THIRD]).unwrap();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let record = seen.clone();
    let mut ui = ApplicationUi::from_components(adapter(), VIEW, move |command, state, _| {
        if let Some(id) = command {
            record.borrow_mut().push(id);
        }
        rows(state, &keys)
    })
    .unwrap();
    let mouse = |ui: &mut ApplicationUi, state| {
        let _ = ui
            .input
            .as_mut()
            .unwrap()
            .adapter
            .handle_mouse_button(state, MouseButton::Left);
    };
    for (x, pressed, drag) in [(4., Some(FIRST), None), (238., None, Some(LIST))] {
        let _ = ui
            .input
            .as_mut()
            .unwrap()
            .adapter
            .handle_cursor_position(PhysicalPosition::new(x, 4.))
            .unwrap();
        mouse(&mut ui, ElementState::Pressed);
        assert!(!ui.control_input(VIEW, Tab).unwrap());
        ui.update_input(VIEW, Duration::ZERO).unwrap();
        assert_eq!(ui.input_state().unwrap().pressed(), pressed);
        assert_eq!(ui.input_state().unwrap().scroll_dragging(), drag);
        assert!(!ui.focus_control(VIEW, SECOND).unwrap());
        assert!(!ui.control_input(VIEW, Enter).unwrap());
        mouse(&mut ui, ElementState::Released);
        assert!(!ui.control_input(VIEW, Space).unwrap());
        ui.update_input(VIEW, Duration::ZERO).unwrap();
        assert_eq!(*seen.borrow(), [FIRST]);
    }
    assert!(ui.focus_control(VIEW, SECOND).unwrap());
    assert!(ui.control_input(VIEW, Space).unwrap());
    assert_eq!(*seen.borrow(), [FIRST, SECOND]);
}
