use super::*;
use crate::{
    KeyboardInput, Point, PointerInput, Size, UiInputState, UiLayout, handle_input,
    handle_keyboard_input, handle_scroll_input, layout_with_input_state,
};
use std::num::NonZeroU32;

#[derive(Clone, Debug, Eq, PartialEq)]
enum Edit {
    Select(usize),
    Set(usize, bool),
}

const ROOT: WidgetId = WidgetId::new(1);
const LIST: WidgetId = WidgetId::new(2);

fn key(index: usize) -> WidgetId {
    LIST.child("row").child(&index.to_string())
}

struct Record(usize);

impl Component<Edit> for Record {
    fn render(self) -> Element<Edit> {
        let id = key(self.0);
        row(id)
            .child(Widget::label(id.child("name"), self.0.to_string()))
            .child(button(id.child("open"), "Open", self.0).map(Edit::Select))
    }
}

fn press(
    tree: &UiTree,
    layout: &UiLayout,
    state: &mut UiInputState,
    input: KeyboardInput,
) -> UiResponse {
    handle_keyboard_input(tree, layout, state, input).unwrap()
}

#[test]
fn accessible_label_is_explicit_and_independent_of_visible_text() {
    let plain = Widget::button(ROOT, "+");
    let named = plain.clone().with_accessible_label("Zoom in");
    assert_eq!(plain.accessible_label(), None);
    assert_ne!(plain, named);
    assert_eq!(named.text(), Some("+"));
    assert_eq!(named.accessible_label(), Some("Zoom in"));
    let changed = named
        .clone()
        .with_accessible_label(String::from("Add layer"));
    assert_eq!(changed.accessible_label(), Some("Add layer"));
    assert_eq!(named.accessible_label(), Some("Zoom in"));
    assert_eq!(changed.kind(), plain.kind());
    let map = Widget::custom(ROOT, LayoutKind::Absolute).with_accessible_label("Select tile");
    assert_eq!(map.text(), None);
    assert_eq!(map.accessible_label(), Some("Select tile"));
}

#[test]
fn accessible_label_survives_typed_mapping_and_virtual_row_mounting() {
    let mut state = UiInputState::default();
    let keys = ListKeys::new(vec![key(0)]).unwrap();
    let rows = list(1, 24)
        .keyed_rows(&mut state, &keys, |index, id| {
            button(id, "+", index)
                .with_accessible_label(format!("Add layer {}", index + 1))
                .map(Edit::Select)
        })
        .unwrap();
    let (tree, actions) = rows.build().unwrap();
    let control = &tree.root().children()[0].children()[0];
    assert_eq!(control.accessible_label(), Some("Add layer 1"));
    assert_eq!(control.text(), Some("+"));
    assert_eq!(tree.root().accessible_label(), None);
    let layout = layout_with_input_state(&tree, Size::new(160, 24), &state).unwrap();
    press(&tree, &layout, &mut state, KeyboardInput::Tab);
    let event = press(&tree, &layout, &mut state, KeyboardInput::Enter);
    assert_eq!(actions.resolve(&event), Some(Edit::Select(0)));
}

#[test]
fn local_keys_follow_the_record_across_reorder_and_resize() {
    assert_ne!(ROOT.child("ab").child("c"), ROOT.child("a").child("bc"));
    assert_ne!(ROOT.child(""), ROOT);
    assert_ne!(ROOT.child("open"), LIST.child("open"));
    assert_ne!(list(1, 24).row_id("content"), LIST.child("content"));
    let mut state = UiInputState::default();
    let open = key(3).child("open");
    for (width, order) in [(240, vec![3, 5]), (960, vec![8, 5, 3])] {
        let (tree, actions) = column(ROOT)
            .children(order.into_iter().map(Record))
            .build()
            .unwrap();
        let layout = layout_with_input_state(&tree, Size::new(width, 120), &state).unwrap();
        state.reconcile(&layout);
        if width == 240 {
            let tab = press(&tree, &layout, &mut state, KeyboardInput::Tab);
            assert_eq!(actions.resolve(&tab), None);
        }
        assert_eq!(state.focused(), Some(open));
        let event = press(&tree, &layout, &mut state, KeyboardInput::Enter);
        assert_eq!(actions.resolve(&event), Some(Edit::Select(3)));
    }
}

#[test]
fn building_validates_raw_widgets_and_bindings_together() {
    let bad = column(ROOT)
        .child(button(LIST, "Open", ()))
        .child(Widget::label(LIST, "Name"));
    assert_eq!(bad.build().err(), Some(UiError::DuplicateWidgetId(LIST)));
    let leaf = button(ROOT, "Open", ()).child(Widget::label(LIST, "Name"));
    assert_eq!(
        leaf.build().err(),
        Some(UiError::NonContainerHasChildren(ROOT))
    );
    let view = || row(ROOT).child(Record(2));
    let shallow = UiLimits {
        max_depth: 2,
        ..UiLimits::default()
    };
    assert_eq!(
        view().build_with_limits(shallow).err(),
        Some(UiError::TooDeep { limit: 2 })
    );
    let small = UiLimits {
        max_widgets: 3,
        ..UiLimits::default()
    };
    assert_eq!(
        view().build_with_limits(small).err(),
        Some(UiError::TooManyWidgets { limit: 3 })
    );
}

#[test]
fn pointer_and_keyboard_map_proposed_values_and_skip_disabled_controls() {
    let (tree, actions) = column(ROOT)
        .child(checkbox(key(0), "Grid", false, |v| v).map(|v| Edit::Set(0, v)))
        .child(button(key(1), "Reset", Edit::Select(1)).with_enabled(false))
        .child(toggle(key(2), "Snap", true, |v| Edit::Set(2, v)))
        .build()
        .unwrap();
    let mut state = UiInputState::default();
    let layout = layout_with_input_state(&tree, Size::new(160, 120), &state).unwrap();
    let p = Point::new(150, 6);
    let down = handle_input(&tree, &layout, &mut state, PointerInput::PrimaryDown(p)).unwrap();
    assert_eq!(actions.resolve(&down), None);
    assert!(down.actions().contains(&UiAction::Focused(key(0))));
    let up = handle_input(&tree, &layout, &mut state, PointerInput::PrimaryUp(p)).unwrap();
    assert_eq!(actions.resolve(&up), Some(Edit::Set(0, true)));
    assert!(!state.focus(&layout, key(1)));
    assert_eq!(state.focused(), Some(key(0)));
    for direction in [KeyboardInput::Tab, KeyboardInput::ShiftTab] {
        press(&tree, &layout, &mut state, direction);
        assert_eq!(state.focused(), Some(key(2)));
        let event = press(&tree, &layout, &mut state, KeyboardInput::Space);
        assert_eq!(actions.resolve(&event), Some(Edit::Set(2, false)));
        press(&tree, &layout, &mut state, direction);
        assert_eq!(state.focused(), Some(key(0)));
    }
    handle_input(
        &tree,
        &layout,
        &mut state,
        PointerInput::PrimaryDown(Point::new(10, 110)),
    )
    .unwrap();
    assert_eq!(state.focused(), None);
}

#[test]
fn measured_controls_outside_a_resized_window_cannot_be_activated() {
    struct Measure;
    impl crate::UiMeasurer for Measure {
        type Error = std::convert::Infallible;
        fn measure(&mut self, _: &Widget, _: Size) -> Result<Size, Self::Error> {
            Ok(Size::new(90, 16))
        }
    }

    let (tree, actions) = row(ROOT)
        .child(button(key(0), "First", 0))
        .child(button(key(1), "Second", 1))
        .build()
        .unwrap();
    let mut state = UiInputState::default();
    let layout = |width, state: &UiInputState| {
        crate::layout_with_measurer_and_input_state(
            &tree,
            Size::new(width, 48),
            &mut Measure,
            state,
        )
        .unwrap()
    };
    let wide = layout(240, &state);
    assert!(state.focus(&wide, key(1)));
    let narrow = layout(96, &state);
    let enter = press(&tree, &narrow, &mut state, KeyboardInput::Enter);
    assert_eq!(actions.resolve(&enter), None);
    assert!(!state.focus(&narrow, key(1)));
    let tab = press(&tree, &narrow, &mut state, KeyboardInput::Tab);
    assert_eq!(tab.target(), Some(key(0)));
    let down = handle_input(
        &tree,
        &narrow,
        &mut state,
        PointerInput::PrimaryDown(Point::new(110, 4)),
    )
    .unwrap();
    assert_eq!(down.target(), None);
}

#[test]
fn nested_custom_control_routes_only_the_actual_activation() {
    let (tree, actions) = custom(ROOT, LayoutKind::Column, 1)
        .child(button(LIST, "Child", 2))
        .build()
        .unwrap();
    let mut state = UiInputState::default();
    let layout = layout_with_input_state(&tree, Size::new(240, 100), &state).unwrap();
    let child = Point::new(4, 4);
    let parent = Point::new(4, 48);
    for (start, end, expected) in [
        (parent, child, None),
        (child, child, Some(2)),
        (parent, parent, Some(1)),
    ] {
        let down =
            handle_input(&tree, &layout, &mut state, PointerInput::PrimaryDown(start)).unwrap();
        assert_eq!(actions.resolve(&down), None);
        let release =
            handle_input(&tree, &layout, &mut state, PointerInput::PrimaryUp(end)).unwrap();
        assert_eq!(actions.resolve(&release), expected);
    }
    let activate = press(&tree, &layout, &mut state, KeyboardInput::Enter);
    assert_eq!(actions.resolve(&activate), Some(1));
}

#[test]
fn model_change_retires_stale_focus_hover_and_press() {
    let mut state = UiInputState::default();
    let size = Size::new(240, 80);
    let p = Point::new(8, 8);
    let (tree, _) = column(ROOT)
        .child(button(key(1), "Open", 1))
        .build()
        .unwrap();
    let layout = layout_with_input_state(&tree, size, &state).unwrap();
    handle_input(&tree, &layout, &mut state, PointerInput::PrimaryDown(p)).unwrap();
    assert_eq!(state.pressed(), Some(key(1)));
    let (tree, actions) = column(ROOT)
        .child(button(key(2), "Next", 2))
        .build()
        .unwrap();
    let layout = layout_with_input_state(&tree, size, &state).unwrap();
    state.reconcile(&layout);
    assert_eq!(
        (state.focused(), state.hovered(), state.pressed()),
        (None, None, None)
    );
    let event = handle_input(&tree, &layout, &mut state, PointerInput::PrimaryUp(p)).unwrap();
    assert_eq!(actions.resolve(&event), None);
}

fn list(count: usize, height: u32) -> UniformList {
    UniformList::new(LIST, count, NonZeroU32::new(24).unwrap(), height).unwrap()
}

fn mount(
    list: UniformList,
    state: &mut UiInputState,
    size: Size,
) -> (UiTree, ActionMap<usize>, UiLayout) {
    let mut built = Vec::new();
    let rows = list.rows(state, |i| {
        built.push(i);
        button(list.row_id(&i.to_string()), i.to_string(), i)
    });
    assert!(built.into_iter().eq(list.range(state)));
    let (tree, actions) = column(ROOT).child(rows).build().unwrap();
    let layout = layout_with_input_state(&tree, size, state).unwrap();
    assert_eq!(layout.paint_order().len(), list.range(state).len() + 3);
    (tree, actions, layout)
}

#[test]
fn wheel_mounts_only_the_visible_range_and_neighbors() {
    let mut state = UiInputState::default();
    let rows = list(100_000, 48);
    let p = Point::new(8, 4);
    let (tree, _, layout) = mount(rows, &mut state, Size::new(220, 48));
    assert_eq!(rows.range(&state), 0..3);
    assert!(state.focus(&layout, key(0)));
    assert!(!state.focus(&layout, key(2)));
    let event = handle_scroll_input(&tree, &layout, &mut state, p, -24_003).unwrap();
    assert_eq!(event.actions(), &[UiAction::Scrolled(LIST)]);
    assert_eq!(rows.range(&state), 999..1004);
    let (tree, actions, layout) = mount(rows, &mut state, Size::new(920, 48));
    assert_eq!(layout.bounds(key(1000)).unwrap().origin, Point::new(0, -3));
    assert_eq!(layout.bounds(key(1000)).unwrap().size, Size::new(920, 24));
    assert_eq!(layout.clip(key(1000)), layout.bounds(LIST));
    assert_eq!(
        layout.bounds(LIST.child("content")).unwrap().size.height,
        2_400_000
    );
    let hidden = press(&tree, &layout, &mut state, KeyboardInput::Enter);
    assert_eq!(actions.resolve(&hidden), None);
    press(&tree, &layout, &mut state, KeyboardInput::Tab);
    assert_eq!(state.focused(), Some(key(1000)));
    assert_eq!(state.scroll_offset(LIST), 24_000);
    let (tree, actions, layout) = mount(rows, &mut state, Size::new(920, 48));
    handle_input(&tree, &layout, &mut state, PointerInput::PrimaryDown(p)).unwrap();
    let up = handle_input(&tree, &layout, &mut state, PointerInput::PrimaryUp(p)).unwrap();
    assert_eq!(actions.resolve(&up), Some(1000));
}

#[test]
fn tab_crosses_both_edges_of_the_virtual_viewport() {
    let mut state = UiInputState::default();
    let rows = list(50_000, 48);
    let size = Size::new(240, 48);
    let (tree, actions, layout) = mount(rows, &mut state, size);
    assert!(state.focus(&layout, key(1)));
    let down = press(&tree, &layout, &mut state, KeyboardInput::Tab);
    assert_eq!(
        down.actions(),
        &[UiAction::Focused(key(2)), UiAction::Scrolled(LIST)]
    );
    assert_eq!(actions.resolve(&down), None);
    assert_eq!(state.scroll_offset(LIST), 24);
    let (tree, actions, layout) = mount(rows, &mut state, size);
    let activate = press(&tree, &layout, &mut state, KeyboardInput::Enter);
    assert_eq!(actions.resolve(&activate), Some(2));
    press(&tree, &layout, &mut state, KeyboardInput::ShiftTab);
    let up = press(&tree, &layout, &mut state, KeyboardInput::ShiftTab);
    assert_eq!(
        up.actions(),
        &[UiAction::Focused(key(0)), UiAction::Scrolled(LIST)]
    );
    assert_eq!(state.scroll_offset(LIST), 0);
}

#[test]
fn vertical_tab_skips_controls_beyond_the_right_edge_of_a_row() {
    let rows = list(2, 24);
    let mut state = UiInputState::default();
    let controls =
        rows.rows(&mut state, |i| {
            let id = key(i);
            let indent = if i == 0 { 0 } else { 120 };
            row(id)
                .child(Widget::spacer(id.child("indent")).with_constraints(
                    LayoutConstraints::auto().with_width(Dimension::Points(indent)),
                ))
                .child(button(id.child("open"), "Open", i))
        });
    let (tree, _) = column(ROOT).child(controls).build().unwrap();
    let layout = layout_with_input_state(&tree, Size::new(96, 24), &state).unwrap();
    let first = key(0).child("open");
    assert!(state.focus(&layout, first));
    let tab = press(&tree, &layout, &mut state, KeyboardInput::Tab);
    assert_eq!(tab.target(), Some(first));
    assert_eq!(state.scroll_offset(LIST), 0);
}

#[test]
fn reveal_preserves_a_record_on_sort_and_filter_clamps_the_offset() {
    let mut state = UiInputState::default();
    let size = Size::new(320, 72);
    let rows = list(50_000, 72);
    let (_, _, layout) = mount(rows, &mut state, size);
    assert!(state.focus(&layout, key(0)));
    assert!(rows.reveal(&mut state, 49_999));
    assert_eq!(rows.range(&state), 49_996..50_000);
    let reversed = rows.rows(&mut state, |i| {
        button(key(49_999 - i), "Changed", 49_999 - i)
    });
    let (tree, actions) = column(ROOT).child(reversed).build().unwrap();
    let layout = layout_with_input_state(&tree, size, &state).unwrap();
    state.reconcile(&layout);
    assert_eq!(state.focused(), Some(key(0)));
    assert_eq!(layout.bounds(key(0)).unwrap().origin.y, 48);
    let event = press(&tree, &layout, &mut state, KeyboardInput::Enter);
    assert_eq!(actions.resolve(&event), Some(0));
    let (_, _, layout) = mount(list(0, 72), &mut state, size);
    state.reconcile(&layout);
    assert_eq!(state.scroll_offset(LIST), 0);
    assert_eq!(state.focused(), None);
}

#[test]
fn scrollbar_drag_remounts_the_last_page_without_clicking_a_row() {
    let rows = list(100_000, 96);
    let size = Size::new(240, 96);
    let mut state = UiInputState::default();
    let (tree, actions, layout) = mount(rows, &mut state, size);
    let down = handle_input(
        &tree,
        &layout,
        &mut state,
        PointerInput::PrimaryDown(Point::new(239, 2)),
    )
    .unwrap();
    assert_eq!(actions.resolve(&down), None);
    assert_eq!(state.scroll_dragging(), Some(LIST));
    let end = Point::new(239, 95);
    let drag = handle_input(&tree, &layout, &mut state, PointerInput::Move(end)).unwrap();
    assert_eq!(drag.actions(), &[UiAction::Scrolled(LIST)]);
    assert_eq!(rows.range(&state), 99_995..100_000);
    let (tree, actions, layout) = mount(rows, &mut state, size);
    assert_eq!(layout.bounds(key(99_999)).unwrap().origin.y, 72);
    let up = handle_input(&tree, &layout, &mut state, PointerInput::PrimaryUp(end)).unwrap();
    assert_eq!(actions.resolve(&up), None);
    assert_eq!(state.scroll_dragging(), None);
    assert_eq!(state.focused(), None);
}

#[test]
fn virtual_ranges_are_bounded_before_rendering() {
    let mut state = UiInputState::default();
    assert!(list(100_000, 0).range(&state).is_empty());
    assert!(!list(100, 0).reveal(&mut state, 10));
    assert!(!list(100, 24).reveal(&mut state, 100));
    let one = NonZeroU32::MIN;
    assert_eq!(
        UniformList::new(LIST, usize::MAX, one, 48).unwrap_err(),
        UiError::CoordinateOverflow
    );
    assert!(matches!(
        UniformList::new(LIST, 200_000, one, 200_000),
        Err(UiError::TooManyWidgets { .. })
    ));
}
