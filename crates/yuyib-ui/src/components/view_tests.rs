use super::*;
use crate::{
    KeyboardInput, Point, PointerInput, Size, UiInputState, handle_input, handle_keyboard_input,
    handle_scroll_input,
};
use std::num::NonZeroU32;

const ROOT: WidgetId = WidgetId::new(1);
const FIRST: WidgetId = WidgetId::new(2);
const LAST: WidgetId = WidgetId::new(3);
const MENU: WidgetId = WidgetId::new(4);
const LIST: WidgetId = WidgetId::new(5);
const SIZE: Size = Size::new(420, 260);

#[derive(Clone, Debug, Default, PartialEq)]
struct Model {
    other: bool,
    choice: Option<usize>,
    row: Option<usize>,
    invalid: bool,
}

#[derive(Clone)]
enum Action {
    Page(bool),
    Pick(usize),
    Row(usize),
}

fn item(i: usize) -> WidgetId {
    MENU.child(&i.to_string())
}

impl View for Model {
    type Action = Action;
    fn update(&mut self, action: Action) {
        match action {
            Action::Page(other) => self.other = other,
            Action::Pick(i) => self.choice = Some(i),
            Action::Row(i) => self.row = Some(i),
        }
    }

    fn render(&self, size: Size, state: &mut UiInputState) -> Result<Element<Action>, UiError> {
        let pages = tabs(
            ROOT.child("tabs"),
            if self.other { LAST } else { FIRST },
            [
                Choice::new(FIRST, "First", false),
                Choice::new(ROOT.child("disabled"), "Disabled", true).with_enabled(false),
                Choice::new(LAST, "Last", true),
            ],
        )
        .map(Action::Page);
        let menu = menu_button(
            MENU,
            "Choose",
            (0..20).map(|i| Choice::new(item(i), i.to_string(), i).with_enabled(i != 1)),
        )
        .map(Action::Pick);
        let root = column(ROOT).child(pages).child(menu);
        if self.invalid {
            return Ok(root.child(Widget::label(ROOT, "duplicate")));
        }
        if self.other {
            return Ok(root);
        }
        let rows = UniformList::new(
            LIST,
            100_000,
            NonZeroU32::new(32).unwrap(),
            size.height.saturating_sub(88),
        )?;
        Ok(root.child(rows.rows(state, |i| {
            button(rows.row_id(&i.to_string()), "Row", Action::Row(i))
        })))
    }
}

type Screen = ViewState<Model>;

fn click(view: &mut Screen, point: Point) {
    for input in [
        PointerInput::PrimaryDown(point),
        PointerInput::PrimaryUp(point),
    ] {
        view.route::<UiError>(|tree, layout, state| {
            Ok(vec![handle_input(tree, layout, state, input)?])
        })
        .unwrap();
    }
}

fn press(view: &mut Screen, key: KeyboardInput) {
    view.route::<UiError>(|tree, layout, state| {
        Ok(vec![handle_keyboard_input(tree, layout, state, key)?])
    })
    .unwrap();
}

fn wheel(view: &mut Screen, amount: i32) {
    view.route::<UiError>(|tree, layout, state| {
        Ok(vec![handle_scroll_input(
            tree,
            layout,
            state,
            Point::new(15, 140),
            amount,
        )?])
    })
    .unwrap();
}

#[test]
fn unchanged_dispatch_skips_render_and_invalid_edit_preserves_the_frame() {
    let mut view = Screen::new(Model::default(), SIZE).unwrap();
    assert!(view.focus(MENU));
    let before = view.revision();
    assert!(!view.dispatch(Action::Page(false)).unwrap());
    assert!(!view.resize(SIZE).unwrap());
    assert_eq!(
        view.update(|state| state.invalid = true),
        Err(UiError::DuplicateWidgetId(ROOT))
    );
    assert_eq!(view.model(), &Model::default());
    assert_eq!(view.revision(), before);
    assert_eq!(view.active().input().focused(), Some(MENU));
    assert!(
        view.update(|state| {
            state.choice = Some(2);
            state.row = Some(9);
        })
        .unwrap()
    );
    assert_eq!(view.revision(), before + 1);
    assert_eq!(view.active().input().focused(), Some(MENU));
}

#[test]
fn tabs_skip_disabled_choices_and_keep_parked_scroll_after_resize() {
    let mut view = Screen::new(Model::default(), SIZE).unwrap();
    wheel(&mut view, -32_000);
    assert_eq!(view.active().input().scroll_offset(LIST), 32_000);
    click(&mut view, Point::new(12, 90));
    assert_eq!(view.model().row, Some(1000));
    let id = view.active().input().focused();
    view.resize(Size::new(260, 210)).unwrap();
    assert_eq!(view.active().input().focused(), id);
    assert_eq!(view.active().input().scroll_offset(LIST), 32_000);
    assert!(view.focus(FIRST));
    assert!(view.navigate(Navigation::Right).unwrap());
    assert!(view.model().other);
    assert_eq!(view.active().input().focused(), Some(LAST));
    assert!(view.active().layout().bounds(LIST).is_none());
    view.navigate(Navigation::Left).unwrap();
    assert_eq!(view.active().input().focused(), Some(FIRST));
    assert_eq!(view.active().input().scroll_offset(LIST), 32_000);
    click(&mut view, Point::new(230, 15));
    assert!(view.model().other);
    click(&mut view, Point::new(12, 15));
    assert!(!view.model().other);
}

#[test]
fn popup_is_modal_and_restores_focus_after_selection_or_esc() {
    let mut view = Screen::new(Model::default(), SIZE).unwrap();
    assert!(!view.navigate(Navigation::Escape).unwrap());
    click(&mut view, Point::new(12, 60));
    assert_eq!(view.open_menu(), Some(MENU));
    assert!(!view.focus(FIRST));
    assert_eq!(view.active().input().focused(), Some(item(0)));
    let revision = view.revision();
    view.navigate(Navigation::Down).unwrap();
    assert_eq!(view.active().input().focused(), Some(item(2)));
    assert_eq!(view.revision(), revision);
    view.navigate(Navigation::End).unwrap();
    assert_eq!(view.active().input().focused(), Some(item(19)));
    assert!(view.active().layout().paint_order().len() < 12);
    view.navigate(Navigation::Down).unwrap();
    assert_eq!(view.active().input().focused(), Some(item(0)));
    view.navigate(Navigation::Escape).unwrap();
    assert_eq!(view.open_menu(), None);
    assert_eq!(view.active().input().focused(), Some(MENU));
    assert_eq!(view.model().choice, None);
    assert!(!view.focus(item(0)));
    view.navigate(Navigation::Up).unwrap();
    press(&mut view, KeyboardInput::Enter);
    assert_eq!(view.model().choice, Some(19));
    assert_eq!(view.active().input().focused(), Some(MENU));
    assert_eq!(view.open_menu(), None);
    press(&mut view, KeyboardInput::Space);
    click(&mut view, Point::new(12, 8));
    assert_eq!(view.model().choice, Some(0));
    assert_eq!(view.active().input().focused(), Some(MENU));
}

#[test]
fn click_away_never_passes_through_and_focus_loss_cancels_the_menu() {
    let mut view = Screen::new(Model::default(), SIZE).unwrap();
    click(&mut view, Point::new(12, 60));
    wheel(&mut view, -128);
    assert_eq!(view.layers().next().unwrap().input().scroll_offset(LIST), 0);
    click(&mut view, Point::new(260, 120));
    assert_eq!(view.open_menu(), None);
    assert_eq!(view.model().row, None);
    assert_eq!(view.active().input().focused(), Some(MENU));
    click(&mut view, Point::new(420, 120));
    click(&mut view, Point::new(-1, 120));
    click(&mut view, Point::new(10, 260));
    assert_eq!(view.model(), &Model::default());
    click(&mut view, Point::new(12, 60));
    view.route::<UiError>(|_, _, input| {
        input.clear();
        Ok(vec![])
    })
    .unwrap();
    assert_eq!(view.open_menu(), None);
    assert_eq!(view.active().input().focused(), None);
    press(&mut view, KeyboardInput::Enter);
    assert_eq!(view.model(), &Model::default());
}

#[test]
fn resize_cancels_overlay_press_and_never_activates_hidden_rows() {
    let mut view = Screen::new(Model::default(), SIZE).unwrap();
    click(&mut view, Point::new(12, 60));
    let point = Point::new(20, 10);
    view.route::<UiError>(|tree, layout, state| {
        Ok(vec![handle_input(
            tree,
            layout,
            state,
            PointerInput::PrimaryDown(point),
        )?])
    })
    .unwrap();
    view.resize(Size::new(120, 110)).unwrap();
    assert_eq!(view.open_menu(), None);
    assert_eq!(view.active().input().focused(), Some(MENU));
    view.route::<UiError>(|tree, layout, state| {
        Ok(vec![handle_input(
            tree,
            layout,
            state,
            PointerInput::PrimaryUp(point),
        )?])
    })
    .unwrap();
    assert_eq!(view.model(), &Model::default());
    view.resize(Size::new(0, 0)).unwrap();
    assert!(!view.navigate(Navigation::Down).unwrap());
    press(&mut view, KeyboardInput::Space);
    assert_eq!(view.open_menu(), None);
    assert_eq!(view.model(), &Model::default());
}

#[test]
fn scroll_cancels_a_row_press_without_losing_its_keyboard_focus() {
    let mut view = Screen::new(Model::default(), SIZE).unwrap();
    let point = Point::new(12, 108);
    let pointer = |view: &mut Screen, event| {
        view.route::<UiError>(|tree, layout, state| {
            Ok(vec![handle_input(tree, layout, state, event)?])
        })
        .unwrap();
    };
    pointer(&mut view, PointerInput::PrimaryDown(point));
    let id = view.active().input().pressed().unwrap();
    wheel(&mut view, -4);
    assert_eq!(view.active().input().hovered(), None);
    assert_eq!(view.active().input().pressed(), None);
    pointer(&mut view, PointerInput::PrimaryUp(point));
    assert_eq!(view.model().row, None);
    wheel(&mut view, -32_000);
    assert_eq!(view.active().input().focused(), Some(id));
    assert_eq!(view.active().visible_bounds(id), None);
    press(&mut view, KeyboardInput::Enter);
    assert_eq!(view.model().row, None);
    wheel(&mut view, 32_000);
    press(&mut view, KeyboardInput::Enter);
    assert_eq!(view.model().row, Some(0));
}

#[test]
fn menu_with_no_available_command_cannot_open_or_take_focus() {
    for items in [
        vec![],
        vec![Choice::new(item(0), "Disabled", 0).with_enabled(false)],
    ] {
        let (tree, _) = column(ROOT)
            .child(menu_button(MENU, "Empty", items))
            .build()
            .unwrap();
        let layout = crate::layout(&tree, SIZE).unwrap();
        assert!(!UiInputState::default().focus(&layout, MENU));
    }
    let duplicate = [Choice::new(item(0), "A", 0), Choice::new(item(0), "B", 1)];
    assert!(matches!(
        menu_button(MENU, "Duplicate", duplicate).build(),
        Err(UiError::DuplicateWidgetId(id)) if id == item(0)
    ));
    let content = MENU.child("menu").child("content");
    let choices = (0..100)
        .map(|i| Choice::new(item(i), "Item", i))
        .chain([Choice::new(content, "Collision", 100)]);
    assert!(matches!(
        menu_button(MENU, "Menu", choices).build(),
        Err(UiError::DuplicateWidgetId(id)) if id == content
    ));
}

#[test]
fn failing_input_keeps_the_prior_popup_frame_and_selected_command() {
    let mut view = Screen::new(Model::default(), SIZE).unwrap();
    assert!(view.focus(MENU));
    view.navigate(Navigation::Down).unwrap();
    view.navigate(Navigation::End).unwrap();
    let revision = view.revision();
    let result = view.route::<UiError>(|_, _, input| {
        input.clear();
        Err(UiError::CoordinateOverflow)
    });
    assert_eq!(result, Err(UiError::CoordinateOverflow));
    assert!(matches!(
        view.resize(Size::new(400, u32::MAX)),
        Err(UiError::TooManyWidgets { .. })
    ));
    assert_eq!(view.size(), SIZE);
    assert_eq!(
        view.update(|model| model.invalid = true),
        Err(UiError::DuplicateWidgetId(ROOT))
    );
    assert_eq!(view.revision(), revision);
    assert_eq!(view.open_menu(), Some(MENU));
    assert_eq!(view.active().input().focused(), Some(item(19)));
    press(&mut view, KeyboardInput::Enter);
    assert_eq!(view.model().choice, Some(19));
    assert_eq!(view.active().input().focused(), Some(MENU));
}

#[test]
fn kinetic_list_remounts_only_after_motion_and_settles_before_tab_or_data_changes() {
    use crate::UiScrollInertia;
    use std::time::Duration;
    let mut view = Screen::new(Model::default(), SIZE).unwrap();
    let policy = UiScrollInertia::default();
    view.set_scroll_inertia(Some(policy));
    wheel(&mut view, -64);
    let revision = view.revision();
    assert!(view.advance_scroll(Duration::from_nanos(1)).unwrap());
    assert_eq!(view.revision(), revision);
    assert!(view.advance_scroll(policy.duration() / 2).unwrap());
    assert_eq!(view.active().input().scroll_offset(LIST), 112);
    assert!(view.active().layout().paint_order().len() < 20);
    assert_eq!(view.revision(), revision + 1);
    view.dispatch(Action::Page(true)).unwrap();
    assert!(!view.advance_scroll(policy.duration()).unwrap());
    view.dispatch(Action::Page(false)).unwrap();
    assert_eq!(view.active().input().scroll_offset(LIST), 112);
    wheel(&mut view, -20);
    view.dispatch(Action::Row(12)).unwrap();
    assert!(!view.advance_scroll(policy.duration()).unwrap());
    assert_eq!(view.active().input().scroll_offset(LIST), 132);
    wheel(&mut view, -20);
    view.resize(Size::new(220, 280)).unwrap();
    assert!(!view.advance_scroll(policy.duration()).unwrap());
    assert_eq!(view.active().input().scroll_offset(LIST), 152);
    assert_eq!(view.active().input().scroll_inertia(), Some(policy));
}

#[test]
fn modal_scroll_motion_does_not_transfer_to_the_underlying_list() {
    let mut view = Screen::new(Model::default(), SIZE).unwrap();
    let policy = crate::UiScrollInertia::default();
    view.set_scroll_inertia(Some(policy));
    wheel(&mut view, -32);
    assert!(view.focus(MENU));
    assert!(view.navigate(Navigation::Down).unwrap());
    assert_eq!(view.open_menu(), Some(MENU));
    let first = view.active().visible_bounds(item(0)).unwrap();
    let point = Point::new(first.origin.x + 1, first.origin.y + 1);
    view.route::<UiError>(|tree, layout, input| {
        Ok(vec![handle_scroll_input(tree, layout, input, point, -20)?])
    })
    .unwrap();
    assert!(view.advance_scroll(policy.duration() / 2).unwrap());
    assert!(view.navigate(Navigation::Escape).unwrap());
    assert!(!view.advance_scroll(policy.duration()).unwrap());
    assert_eq!(view.active().input().scroll_offset(LIST), 32);
    assert_eq!(view.active().input().focused(), Some(MENU));
}
