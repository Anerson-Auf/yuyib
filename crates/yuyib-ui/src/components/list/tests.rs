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

fn wheel(view: &mut Screen, pixels: i32) {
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

fn press(view: &mut Screen, key: KeyboardInput) {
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
