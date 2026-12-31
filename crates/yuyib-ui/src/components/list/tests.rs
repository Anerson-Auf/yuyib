use super::{ListKeys, UniformList};
use crate::components::{Element, Navigation, View, ViewState, button, column};
use crate::{
    KeyboardInput, Point, PointerInput, Size, UiError, UiInputState, WidgetId, handle_input,
    handle_keyboard_input, handle_scroll_input,
};
use std::num::NonZeroU32;

const ROOT: WidgetId = WidgetId::new(1);
const LIST: WidgetId = WidgetId::new(2);
const SIZE: Size = Size::new(320, 90);

fn key(i: u64) -> WidgetId {
    WidgetId::new(i + 100)
}

fn order(ids: impl IntoIterator<Item = u64>) -> ListKeys {
    ListKeys::new(ids.into_iter().map(key).collect()).unwrap()
}

#[test]
fn host_can_inspect_full_key_order_only_while_the_list_is_mounted() {
    let mut state = UiInputState::default();
    let keys = order((0..1_000).rev());
    let list = UniformList::new(LIST, keys.len(), NonZeroU32::new(32).unwrap(), 64).unwrap();
    assert!(state.list_keys(LIST).is_none());
    let rows = list
        .keyed_rows(&mut state, &keys, |_, id| button(id, "Row", ()))
        .unwrap();
    let tree = column(ROOT).child(rows).build().unwrap().0;
    let layout = crate::layout_with_input_state(&tree, SIZE, &state).unwrap();
    state.reconcile(&layout);
    assert_eq!(state.list_keys(LIST).unwrap().index_of(key(0)), Some(999));
    assert!(layout.bounds(key(0)).is_none());
    let empty = column::<()>(ROOT).build().unwrap().0;
    state.reconcile(&crate::layout_with_input_state(&empty, SIZE, &state).unwrap());
    assert!(state.list_keys(LIST).is_none());
}

#[derive(Clone, PartialEq)]
struct Model {
    keys: ListKeys,
    row: u32,
    activated: Option<WidgetId>,
    disabled: Option<WidgetId>,
    hidden: bool,
}

impl View for Model {
    type Action = WidgetId;

    fn update(&mut self, action: WidgetId) {
        self.activated = Some(action);
    }

    fn render(&self, size: Size, state: &mut UiInputState) -> Result<Element<WidgetId>, UiError> {
        let root = column(ROOT);
        if self.hidden {
            return Ok(root);
        }
        let list = UniformList::new(
            LIST,
            self.keys.len(),
            NonZeroU32::new(self.row).unwrap(),
            size.height,
        )?;
        Ok(root.child(list.keyed_rows(state, &self.keys, |_, id| {
            button(id, id.get().to_string(), id).with_enabled(Some(id) != self.disabled)
        })?))
    }
}

type Screen = ViewState<Model>;

fn screen(keys: ListKeys) -> Screen {
    ViewState::new(
        Model {
            keys,
            row: 24,
            activated: None,
            disabled: None,
            hidden: false,
        },
        SIZE,
    )
    .unwrap()
}

fn wheel<V: View>(view: &mut ViewState<V>, pixels: i32) {
    view.route::<UiError>(|tree, layout, input| {
        Ok(vec![handle_scroll_input(
            tree,
            layout,
            input,
            Point::new(4, 4),
            -pixels,
        )?])
    })
    .unwrap();
}

fn press<V: View>(view: &mut ViewState<V>, key: KeyboardInput) {
    view.route::<UiError>(|tree, layout, input| {
        Ok(vec![handle_keyboard_input(tree, layout, input, key)?])
    })
    .unwrap();
}

fn offset(view: &Screen) -> u32 {
    view.active().input().scroll_offset(LIST)
}

fn focused(view: &Screen) -> Option<WidgetId> {
    view.active().input().focused()
}

#[test]
fn sort_insert_remove_and_filter_preserve_identity_not_indices() {
    let mut view = screen(order(0..50));
    wheel(&mut view, 247);
    assert!(view.focus(key(11)));
    view.update(|m| m.keys = order((100..103).chain(0..50)))
        .unwrap();
    assert_eq!(offset(&view), 13 * 24 + 7);
    assert_eq!(
        view.active().visible_list_rows(LIST).next().unwrap().id,
        key(10)
    );
    assert_eq!(focused(&view), Some(key(11)));
    view.update(|m| m.keys = order((0..50).rev())).unwrap();
    assert_eq!(offset(&view), 37 * 24 + 7);
    assert_eq!(view.active().visible_bounds(key(11)).unwrap().origin.y, 17);
    view.update(|m| m.keys = order((0..25).rev().map(|n| 2 * n)))
        .unwrap();
    assert_eq!(focused(&view), Some(key(10)));
    assert_eq!(offset(&view), 18 * 24 + 7);
    press(&mut view, KeyboardInput::Enter);
    assert_eq!(view.model().activated, Some(key(10)));
    assert!(view.navigate(Navigation::End).unwrap());
    assert_eq!(focused(&view), Some(key(0)));
    view.update(|m| m.keys = order((1..25).rev().map(|n| 2 * n)))
        .unwrap();
    assert_eq!(focused(&view), Some(key(2)));
    assert_eq!(offset(&view), 24 * 24 - SIZE.height);
}

#[test]
fn partial_row_survives_scale_round_trip_zero_size_and_resize() {
    let mut view = screen(order(0..100));
    wheel(&mut view, 247);
    assert!(view.focus(key(11)));
    for (row, within) in [(12, 4), (30, 9), (48, 14), (24, 7)] {
        view.update(|m| m.row = row).unwrap();
        assert_eq!(offset(&view), 10 * row + within);
        assert_eq!(focused(&view), Some(key(11)));
        view.resize(Size::new(140, 0)).unwrap();
        assert!(view.active().visible_list_rows(LIST).next().is_none());
        assert!(!view.navigate_list(LIST, Navigation::End).unwrap());
        press(&mut view, KeyboardInput::Enter);
        assert_eq!(view.model().activated, None);
        view.resize(SIZE).unwrap();
        assert_eq!(focused(&view), Some(key(11)));
        assert_eq!(offset(&view), 10 * row + within);
    }
    assert!(view.focus(key(13)));
    view.resize(Size::new(75, 36)).unwrap();
    assert_eq!(focused(&view), Some(key(13)));
    assert_eq!(
        view.active().visible_bounds(key(13)).unwrap().size.height,
        24
    );
}

#[test]
fn empty_or_unrelated_data_never_inherit_an_activation() {
    for keys in [ListKeys::default(), order(100..200)] {
        let mut view = screen(order(0..50));
        wheel(&mut view, 121);
        assert!(view.focus(key(6)));
        view.update(|m| m.keys = keys).unwrap();
        assert_eq!(offset(&view), 0);
        assert_eq!(focused(&view), None);
        press(&mut view, KeyboardInput::Enter);
        assert_eq!(view.model().activated, None);
        assert_eq!(
            view.navigate_list(LIST, Navigation::Up).unwrap(),
            !view.model().keys.is_empty()
        );
    }
    let mut view = screen(ListKeys::default());
    assert!(view.active().visible_list_rows(LIST).next().is_none());
    assert!(!view.navigate_list(LIST, Navigation::Home).unwrap());
    view.update(|m| m.keys = order(0..5)).unwrap();
    assert_eq!(focused(&view), None);
    assert!(view.navigate_list(LIST, Navigation::Down).unwrap());
    assert_eq!(focused(&view), Some(key(0)));
}

#[test]
fn wheel_overrides_hidden_focus_and_navigation_mounts_only_its_destination() {
    let mut view = screen(order(0..120_001));
    assert!(view.navigate_list(LIST, Navigation::Up).unwrap());
    assert_eq!(focused(&view), Some(key(3)));
    assert!(view.navigate(Navigation::End).unwrap());
    assert_eq!(focused(&view), Some(key(120_000)));
    assert_eq!(offset(&view), 120_001 * 24 - 90);
    let revision = view.revision();
    assert!(view.navigate(Navigation::Down).unwrap());
    assert_eq!(view.revision(), revision);
    assert!(view.navigate(Navigation::Home).unwrap());
    wheel(&mut view, 1_200_007);
    press(&mut view, KeyboardInput::Enter);
    assert_eq!(view.model().activated, None);
    let layer = view.active();
    let rows = layer.visible_list_rows(LIST).collect::<Vec<_>>();
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0].index, 50_000);
    assert_eq!(rows[0].bounds.size.height, 17);
    assert_eq!(rows[4].bounds.size.height, 1);
    assert!(rows.iter().all(|row| row.count == 120_001 && !row.focused));
    assert_eq!(layer.layout().paint_order().len(), 10);
    assert!(view.navigate(Navigation::Down).unwrap());
    assert_eq!(focused(&view), Some(key(50_000)));
    assert_eq!(offset(&view), 1_200_000);
    press(&mut view, KeyboardInput::ShiftTab);
    assert_eq!(focused(&view), Some(key(49_999)));
    press(&mut view, KeyboardInput::Tab);
    press(&mut view, KeyboardInput::Space);
    assert_eq!(view.model().activated, Some(key(50_000)));
    let revision = view.revision();
    assert!(!view.update(|m| m.keys = m.keys.clone()).unwrap());
    assert_eq!(view.revision(), revision);
    view.update(|m| m.hidden = true).unwrap();
    assert!(view.active().input().keyed_lists.is_empty());
    assert!(!view.navigate_list(LIST, Navigation::End).unwrap());
}

#[test]
fn failed_navigation_or_bad_keys_leave_the_last_frame_usable() {
    let mut view = screen(order(0..100));
    view.update(|m| m.disabled = Some(key(99))).unwrap();
    assert!(view.focus(key(1)));
    let revision = view.revision();
    let before = view.active().input().clone();
    assert_eq!(
        view.navigate(Navigation::End),
        Err(UiError::InvalidListRow {
            expected: key(99),
            actual: key(99),
        })
    );
    assert_eq!(view.revision(), revision);
    assert_eq!(view.active().input(), &before);
    let mut ids = (0..100).map(key).collect::<Vec<_>>();
    ids.push(key(90));
    assert_eq!(ListKeys::new(ids), Err(UiError::DuplicateWidgetId(key(90))));
    let mut state = before.clone();
    let list = UniformList::new(LIST, 1, NonZeroU32::MIN, 1).unwrap();
    let mut build =
        |keys: &ListKeys| list.keyed_rows(&mut state, keys, |_, id| button(ROOT, "bad", id));
    assert!(matches!(
        build(&order(0..2)),
        Err(UiError::ListLength {
            list: LIST,
            expected: 1,
            actual: 2
        })
    ));
    assert!(
        matches!(build(&order(0..1)), Err(UiError::InvalidListRow { expected, actual: ROOT }) if expected == key(0))
    );
    for id in [LIST, LIST.child("content")] {
        assert!(
            matches!(build(&ListKeys::new(vec![id]).unwrap()), Err(UiError::DuplicateWidgetId(found)) if found == id)
        );
    }
    assert_eq!(state, before);
    press(&mut view, KeyboardInput::Enter);
    assert_eq!(view.model().activated, Some(key(1)));
}

#[test]
fn reorder_cancels_an_armed_click_and_focus_loss_prevents_resurrection() {
    let mut view = screen(order(0..20));
    let point = Point::new(8, 28);
    let pointer = |view: &mut Screen, event| {
        view.route::<UiError>(|tree, layout, input| {
            Ok(vec![handle_input(tree, layout, input, event)?])
        })
        .unwrap();
    };
    pointer(&mut view, PointerInput::PrimaryDown(point));
    assert_eq!(view.active().input().pressed(), Some(key(1)));
    view.update(|m| m.keys = order((0..20).rev())).unwrap();
    assert_eq!(view.active().input().pressed(), None);
    pointer(&mut view, PointerInput::PrimaryUp(point));
    assert_eq!(view.model().activated, None);
    view.route::<UiError>(|_, _, input| {
        input.clear();
        Ok(Vec::new())
    })
    .unwrap();
    view.update(|m| m.keys = order(0..20)).unwrap();
    assert_eq!(focused(&view), None);
}

#[test]
fn short_viewport_keeps_the_fraction_when_a_complete_focus_slot_fits() {
    for suspend in [false, true] {
        let mut view = screen(order(0..100));
        wheel(&mut view, 247);
        assert!(view.focus(key(13)));
        if suspend {
            view.resize(Size::new(120, 0)).unwrap();
        }
        view.resize(Size::new(120, 50)).unwrap();
        assert_eq!(offset(&view), 12 * 24 + 7);
        assert_eq!(
            view.active().visible_bounds(key(13)).unwrap().size.height,
            24
        );
        assert_eq!(focused(&view), Some(key(13)));
    }
}

#[test]
fn editing_the_second_list_does_not_cancel_a_click_in_the_first() {
    use crate::{UiLayout, UiTree, layout_with_input_state};

    const SECOND: WidgetId = WidgetId::new(3);
    let first = order(0..30);
    let size = Size::new(240, 180);
    let mount = |input: &mut UiInputState, other: &ListKeys| -> (UiTree, UiLayout) {
        let mut root = column(ROOT);
        for (id, keys) in [(LIST, &first), (SECOND, other)] {
            let list = UniformList::new(id, keys.len(), NonZeroU32::new(24).unwrap(), 90).unwrap();
            root = root.child(
                list.keyed_rows(input, keys, |_, id| button(id, "Item", id))
                    .unwrap(),
            );
        }
        let (tree, _) = root.build().unwrap();
        let layout = layout_with_input_state(&tree, size, input).unwrap();
        input.reconcile(&layout);
        (tree, layout)
    };
    let mut input = UiInputState::default();
    let other = order(30..60);
    let (tree, layout) = mount(&mut input, &other);
    handle_scroll_input(&tree, &layout, &mut input, Point::new(8, 24), -247).unwrap();
    handle_scroll_input(&tree, &layout, &mut input, Point::new(8, 100), -125).unwrap();
    let (tree, layout) = mount(&mut input, &other);
    let point = Point::new(8, 24);
    handle_input(&tree, &layout, &mut input, PointerInput::PrimaryDown(point)).unwrap();
    let (tree, layout) = mount(&mut input, &order((30..60).rev()));
    assert_eq!(input.scroll_offset(LIST), 247);
    assert_eq!(input.scroll_offset(SECOND), 24 * 24 + 5);
    assert_eq!(input.focused(), Some(key(11)));
    assert_eq!(input.pressed(), Some(key(11)));
    let result = handle_input(&tree, &layout, &mut input, PointerInput::PrimaryUp(point)).unwrap();
    assert!(
        result
            .actions()
            .contains(&crate::UiAction::Clicked(key(11)))
    );
    let _ = mount(&mut input, &ListKeys::default());
    assert_eq!(input.scroll_offset(SECOND), 0);
    assert_eq!(input.focused(), Some(key(11)));
}

#[derive(Clone, PartialEq)]
struct Panel {
    keys: ListKeys,
    activated: Option<WidgetId>,
    scrollable: bool,
}

impl View for Panel {
    type Action = WidgetId;

    fn update(&mut self, action: WidgetId) {
        self.activated = Some(action);
    }

    fn render(&self, _: Size, input: &mut UiInputState) -> Result<Element<WidgetId>, UiError> {
        use crate::{Dimension, LayoutConstraints, Widget, components::Component};

        let height = |n| {
            LayoutConstraints::auto()
                .with_width(Dimension::Fill)
                .with_height(Dimension::Points(n))
        };
        let list = UniformList::new(LIST, self.keys.len(), NonZeroU32::new(24).unwrap(), 120)?;
        let content = column(ROOT.child("body"))
            .with_constraints(height(140))
            .child(Widget::spacer(ROOT.child("header")).with_constraints(height(20)))
            .child(list.keyed_rows(input, &self.keys, |_, id| button(id, "Item", id))?);
        if self.scrollable {
            Ok(Widget::scroll_view(ROOT).render().child(content))
        } else {
            Ok(column(ROOT).child(content))
        }
    }
}

fn clipped_panel(scrollable: bool) -> ViewState<Panel> {
    let model = Panel {
        keys: order(0..100),
        activated: None,
        scrollable,
    };
    let mut view = ViewState::new(model, Size::new(200, 44)).unwrap();
    assert!(view.focus(key(0)));
    assert_eq!(view.active().visible_list_rows(LIST).count(), 1);
    view
}

#[test]
fn focus_by_key_reaches_an_unmounted_record_in_one_revision() {
    let mut view = screen(order(0..120_001));
    let row = key(95_831);
    assert!(!view.focus(row));
    assert_eq!(view.active().layout().bounds(row), None);
    let revision = view.revision();
    assert!(view.focus_list_row(LIST, row).unwrap());
    assert_eq!(view.revision(), revision + 1);
    assert_eq!(view.model().activated, None);
    assert_eq!(offset(&view), 95_832 * 24 - SIZE.height);
    let focused = view
        .active()
        .visible_list_rows(LIST)
        .find(|r| r.focused)
        .unwrap();
    assert_eq!(
        (focused.id, focused.index, focused.count),
        (row, 95_831, 120_001)
    );
    assert_eq!(focused.bounds.size.height, 24);
    assert!(view.active().layout().paint_order().len() <= 10);
    assert!(view.focus_list_row(LIST, row).unwrap());
    assert_eq!(view.revision(), revision + 1);

    view.update(|m| m.keys = order((0..120_001).rev())).unwrap();
    assert!(view.navigate(Navigation::Home).unwrap());
    assert!(view.focus_list_row(LIST, row).unwrap());
    assert_eq!(offset(&view), 24_170 * 24 - SIZE.height);
    press(&mut view, KeyboardInput::Enter);
    assert_eq!(view.model().activated, Some(row));
}

#[test]
fn focus_by_key_rejects_filtered_hidden_or_invalid_rows_without_losing_state() {
    let mut view = screen(order(0..100));
    view.update(|m| m.keys = order((0..100).step_by(2)))
        .unwrap();
    assert!(view.focus(key(2)));
    view.update(|m| m.disabled = Some(key(80))).unwrap();
    let input = view.active().input().clone();
    let revision = view.revision();
    assert!(!view.focus_list_row(LIST, key(3)).unwrap());
    assert!(!view.focus_list_row(ROOT, key(80)).unwrap());
    assert_eq!(
        view.focus_list_row(LIST, key(80)),
        Err(UiError::InvalidListRow {
            expected: key(80),
            actual: key(80),
        })
    );
    assert_eq!(view.active().input(), &input);
    assert_eq!(view.revision(), revision);
    view.resize(Size::new(0, 0)).unwrap();
    assert!(!view.focus_list_row(LIST, key(80)).unwrap());
    view.resize(SIZE).unwrap();
    assert_eq!(focused(&view), Some(key(2)));
    view.update(|m| m.keys = ListKeys::default()).unwrap();
    assert!(!view.focus_list_row(LIST, key(2)).unwrap());
}

#[test]
fn focus_by_key_cancels_pending_click_and_motion_only_when_accepted() {
    let mut view = screen(order(0..200));
    let point = Point::new(8, 28);
    view.route::<UiError>(|tree, layout, input| {
        Ok(vec![handle_input(
            tree,
            layout,
            input,
            PointerInput::PrimaryDown(point),
        )?])
    })
    .unwrap();
    assert!(!view.focus_list_row(LIST, key(200)).unwrap());
    assert_eq!(view.active().input().pressed(), Some(key(1)));
    assert!(view.focus_list_row(LIST, key(99)).unwrap());
    assert_eq!(view.active().input().pressed(), None);
    view.route::<UiError>(|tree, layout, input| {
        Ok(vec![handle_input(
            tree,
            layout,
            input,
            PointerInput::PrimaryUp(point),
        )?])
    })
    .unwrap();
    assert_eq!(view.model().activated, None);

    view.set_scroll_inertia(Some(crate::UiScrollInertia::default()));
    wheel(&mut view, 23);
    assert!(!view.focus_list_row(LIST, key(200)).unwrap());
    assert_eq!(view.active().input().scroll_inertia_target(), Some(LIST));
    assert!(view.focus_list_row(LIST, key(17)).unwrap());
    assert_eq!(view.active().input().scroll_inertia_target(), None);
    assert_eq!(offset(&view), 17 * 24);
    assert!(
        !view
            .advance_scroll(std::time::Duration::from_secs(1))
            .unwrap()
    );
    assert_eq!(focused(&view), Some(key(17)));
}

#[test]
fn focus_by_key_can_bring_an_entire_clipped_list_back_into_view() {
    for scrollable in [true, false] {
        let mut view = clipped_panel(scrollable);
        view.route::<UiError>(|_, _, input| {
            input.clear();
            Ok(Vec::new())
        })
        .unwrap();
        view.resize(Size::new(200, 12)).unwrap();
        assert_eq!(view.active().visible_bounds(LIST), None);
        let before = view.active().input().clone();
        let revision = view.revision();
        assert_eq!(view.focus_list_row(LIST, key(68)).unwrap(), scrollable);
        if scrollable {
            assert_eq!(view.revision(), revision + 1);
            assert_eq!(view.active().input().focused(), Some(key(68)));
            assert_eq!(
                view.active().visible_bounds(key(68)).unwrap().size.height,
                12
            );
        } else {
            assert_eq!(view.revision(), revision);
            assert_eq!(view.active().input(), &before);
        }
    }
}

#[test]
fn pages_preserve_the_focused_slot_and_partial_row_until_an_edge() {
    let mut view = screen(order(0..32));
    wheel(&mut view, 247);
    assert!(view.focus(key(11)));
    let position = view.active().visible_bounds(key(11)).unwrap();
    for (command, record, scroll) in [
        (Navigation::PageDown, 14, 319),
        (Navigation::PageUp, 11, 247),
    ] {
        let revision = view.revision();
        assert!(view.navigate(command).unwrap());
        assert_eq!(view.revision(), revision + 1);
        assert_eq!(offset(&view), scroll);
        assert_eq!(focused(&view), Some(key(record)));
        assert_eq!(view.active().visible_bounds(key(record)), Some(position));
        assert_eq!(view.model().activated, None);
    }
    for (command, record, scroll) in [
        (Navigation::PageDown, 31, 32 * 24 - 90),
        (Navigation::PageUp, 0, 0),
    ] {
        for _ in 0..11 {
            assert!(view.navigate(command).unwrap());
        }
        assert_eq!(focused(&view), Some(key(record)));
        assert_eq!(offset(&view), scroll);
        let revision = view.revision();
        assert!(view.navigate(command).unwrap());
        assert_eq!(view.revision(), revision);
        press(&mut view, KeyboardInput::Enter);
        assert_eq!(view.model().activated, Some(key(record)));
    }
}

#[test]
fn pages_use_the_clipped_height_and_skip_empty_views() {
    let mut view = clipped_panel(true);
    assert!(view.navigate(Navigation::PageDown).unwrap());
    assert_eq!(view.active().input().focused(), Some(key(1)));
    assert_eq!(view.active().input().scroll_offset(ROOT), 0);
    assert_eq!(view.active().input().scroll_offset(LIST), 24);
    view.resize(Size::new(200, 10)).unwrap();
    assert!(view.navigate(Navigation::PageDown).unwrap());
    assert_eq!(view.active().input().focused(), Some(key(2)));
    view.resize(Size::new(200, 140)).unwrap();
    assert!(view.navigate(Navigation::PageDown).unwrap());
    assert_eq!(view.active().input().focused(), Some(key(7)));
    for key in [Navigation::PageUp, Navigation::PageDown] {
        let mut empty = screen(ListKeys::default());
        assert!(!empty.navigate_list(LIST, key).unwrap());
        let mut hidden = screen(order(0..50));
        hidden.resize(Size::new(300, 0)).unwrap();
        assert!(!hidden.navigate_list(LIST, key).unwrap());
    }
}

#[test]
fn pages_enter_from_visible_records_and_roll_back_an_invalid_destination() {
    for (command, record) in [(Navigation::PageUp, 11), (Navigation::PageDown, 13)] {
        let mut view = screen(order(0..60));
        wheel(&mut view, 247);
        assert!(view.navigate_list(LIST, command).unwrap());
        assert_eq!(focused(&view), Some(key(record)));
    }
    let mut view = screen(order(0..60));
    view.update(|m| m.disabled = Some(key(5))).unwrap();
    assert!(view.focus(key(2)));
    let revision = view.revision();
    let input = view.active().input().clone();
    assert_eq!(
        view.navigate(Navigation::PageDown),
        Err(UiError::InvalidListRow {
            expected: key(5),
            actual: key(5)
        })
    );
    assert_eq!(view.revision(), revision);
    assert_eq!(view.active().input(), &input);
}

#[test]
fn nested_list_reveals_each_destination_before_enter() {
    let mut view = clipped_panel(true);
    for (command, record, outer, inner) in [
        (Navigation::Down, 1, 24, 0),
        (Navigation::End, 99, 96, 2_280),
        (Navigation::Home, 0, 20, 0),
    ] {
        let revision = view.revision();
        assert!(view.navigate(command).unwrap(), "{command:?}");
        let layer = view.active();
        assert_eq!(view.revision(), revision + 1);
        assert_eq!(layer.input().focused(), Some(key(record)));
        assert_eq!(layer.input().scroll_offset(ROOT), outer);
        assert_eq!(layer.input().scroll_offset(LIST), inner);
        assert_eq!(layer.visible_bounds(key(record)).unwrap().size.height, 24);
        press(&mut view, KeyboardInput::Enter);
        assert_eq!(view.model().activated, Some(key(record)));
    }
}

#[test]
fn nested_list_keeps_a_visible_anchor_after_sort_and_outer_resize() {
    let mut view = clipped_panel(true);
    view.update(|m| m.keys = order((0..100).rev())).unwrap();
    assert_eq!(view.active().input().focused(), Some(key(0)));
    assert_eq!(view.active().input().scroll_offset(ROOT), 96);
    view.resize(Size::new(200, 32)).unwrap();
    assert_eq!(view.active().input().scroll_offset(ROOT), 108);
    assert_eq!(
        view.active().visible_bounds(key(0)).unwrap().size.height,
        24
    );
    press(&mut view, KeyboardInput::Enter);
    assert_eq!(view.model().activated, Some(key(0)));
}

#[test]
fn nested_list_unreachable_destination_does_not_publish_a_scroll() {
    let mut view = clipped_panel(false);
    let revision = view.revision();
    let input = view.active().input().clone();
    assert!(!view.navigate(Navigation::End).unwrap());
    assert_eq!(view.revision(), revision);
    assert_eq!(view.active().input(), &input);
    press(&mut view, KeyboardInput::Enter);
    assert_eq!(view.model().activated, Some(key(0)));
}

#[test]
fn nested_list_respects_manual_partial_scroll_on_activation() {
    let mut view = clipped_panel(true);
    // The pointer is over the header, so the wheel moves the outer panel.
    wheel(&mut view, 26);
    let before = view.active().visible_bounds(key(0)).unwrap();
    assert_eq!(before.size.height, 18);
    press(&mut view, KeyboardInput::Enter);
    assert_eq!(view.model().activated, Some(key(0)));
    assert_eq!(view.active().input().scroll_offset(ROOT), 26);
    assert_eq!(view.active().visible_bounds(key(0)), Some(before));
    view.update(|m| m.keys = order((0..100).rev())).unwrap();
    assert_eq!(view.active().input().focused(), Some(key(0)));
    assert!(view.active().visible_bounds(key(0)).is_some());
}

#[test]
fn nested_list_resumes_visible_focus_only_after_minimization() {
    for minimized in [Size::new(0, 0), Size::new(0, 44)] {
        let mut view = clipped_panel(true);
        assert!(view.navigate(Navigation::End).unwrap());
        view.resize(minimized).unwrap();
        view.resize(Size::new(200, 0)).unwrap();
        assert!(!view.navigate(Navigation::PageUp).unwrap());
        view.resize(Size::new(200, 16)).unwrap();
        assert_eq!(view.active().input().focused(), Some(key(99)));
        assert_eq!(
            view.active().visible_bounds(key(99)).unwrap().size.height,
            16
        );
    }

    let mut hidden = clipped_panel(true);
    hidden.resize(Size::new(0, 0)).unwrap();
    hidden.resize(Size::new(200, 44)).unwrap();
    wheel(&mut hidden, 52);
    assert!(hidden.active().visible_bounds(key(0)).is_none());
    hidden.resize(Size::new(0, 0)).unwrap();
    hidden.resize(Size::new(200, 44)).unwrap();
    assert_eq!(hidden.active().input().scroll_offset(ROOT), 52);
    assert!(hidden.active().visible_bounds(key(0)).is_none());
}

#[test]
fn nested_list_home_uses_the_effective_parent_offset_after_growth() {
    let mut view = clipped_panel(true);
    assert!(view.navigate(Navigation::End).unwrap());
    assert_eq!(view.active().input().scroll_offset(ROOT), 96);
    view.resize(Size::new(200, 96)).unwrap();
    assert!(view.navigate(Navigation::Home).unwrap());
    assert_eq!(view.active().input().scroll_offset(ROOT), 20);
    assert_eq!(view.active().visible_bounds(key(0)).unwrap().origin.y, 0);
}
