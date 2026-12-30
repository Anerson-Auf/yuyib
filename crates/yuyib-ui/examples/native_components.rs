//! Run with `cargo run -p yuyib-ui --example native_components`. No window required.

use yuyib_ui::{
    Dimension, KeyboardInput, LayoutConstraints, Point, PointerInput, Size, UiError, UiInputState,
    WidgetId, WidgetStyle,
    components::{Component, Element, button, column, row, toggle},
    handle_input, handle_keyboard_input, layout_with_input_state,
};

#[derive(Clone, Debug, Eq, PartialEq)]
enum Edit {
    Grid(bool),
    Snap(bool),
    Apply,
}

struct Options {
    grid: bool,
    snap: bool,
    width: u32,
}

impl Component<Edit> for &Options {
    fn render(self) -> Element<Edit> {
        let id = WidgetId::from_key("viewport");
        let controls = if self.width < 400 {
            column(id)
        } else {
            row(id)
        };
        controls
            .with_style(WidgetStyle::default().with_gap(8))
            .child(toggle(id.child("grid"), "Сетка", self.grid, Edit::Grid))
            .child(toggle(id.child("snap"), "Привязка", self.snap, Edit::Snap))
            .child(
                button(id.child("apply"), "Применить", Edit::Apply)
                    .with_constraints(LayoutConstraints::auto().with_width(Dimension::Points(120))),
            )
    }
}

fn main() -> Result<(), UiError> {
    let mut model = Options {
        grid: false,
        snap: true,
        width: 280,
    };
    let mut state = UiInputState::default();
    let id = WidgetId::from_key("viewport");
    let (tree, actions) = model.render().build()?;
    let layout = layout_with_input_state(&tree, Size::new(model.width, 120), &state)?;
    let grid = layout.bounds(id.child("grid")).expect("grid toggle");
    let snap = layout.bounds(id.child("snap")).expect("snap toggle");
    assert_eq!(grid.size.width, model.width);
    assert!(snap.origin.y > grid.origin.y);
    assert_eq!(snap.origin.x, grid.origin.x);
    handle_keyboard_input(&tree, &layout, &mut state, KeyboardInput::Tab)?;
    let event = handle_keyboard_input(&tree, &layout, &mut state, KeyboardInput::Space)?;
    if let Some(Edit::Grid(value)) = actions.resolve(&event) {
        model.grid = value;
    }
    assert!(model.grid);

    model.width = 720;
    let (tree, actions) = model.render().build()?;
    let layout = layout_with_input_state(&tree, Size::new(model.width, 120), &state)?;
    state.reconcile(&layout);
    assert_eq!(state.focused(), Some(id.child("grid")));
    let grid = layout.bounds(id.child("grid")).expect("grid toggle");
    let snap = layout.bounds(id.child("snap")).expect("snap toggle");
    assert_eq!(snap.origin.y, grid.origin.y);
    assert!(snap.origin.x > grid.origin.x);
    let origin = layout
        .bounds(id.child("apply"))
        .expect("apply button")
        .origin;
    let point = Point::new(origin.x + 4, origin.y + 4);
    assert_eq!(origin.x + 120, 720);
    handle_input(&tree, &layout, &mut state, PointerInput::PrimaryDown(point))?;
    let release = handle_input(&tree, &layout, &mut state, PointerInput::PrimaryUp(point))?;
    assert_eq!(actions.resolve(&release), Some(Edit::Apply));
    assert_eq!(state.focused(), Some(id.child("apply")));
    println!("280 px, 720 px. Сетка и привязка включены. Фокус на кнопке «Применить».");
    Ok(())
}
