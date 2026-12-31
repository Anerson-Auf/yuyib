//! Колесо прокручивает таблицу до последней строки, затем открывает кнопку под ней.
//! `cargo run --release -p yuyib-ui --example nested_scroll`

use std::{num::NonZeroU32, time::Instant};
use yuyib_ui::{
    Dimension, LayoutConstraints, Point, PointerInput, Size, UiAction, UiError, UiInputState,
    UiLayout, UiTree, Widget, WidgetId,
    components::{Component, UniformList, button, column, row},
    handle_input, handle_scroll_input, layout_with_input_state,
};

const PANEL: WidgetId = WidgetId::new(1);
const TABLE: WidgetId = WidgetId::new(2);
const FOOTER: WidgetId = WidgetId::new(3);
const SIZE: Size = Size::new(1920, 1080);
const HEIGHT: u32 = 36;
const POINT: Point = Point::new(8, 8);

fn mount(list: UniformList, input: &mut UiInputState) -> Result<(UiTree, UiLayout), UiError> {
    let fill = |height| {
        LayoutConstraints::auto()
            .with_width(Dimension::Fill)
            .with_height(Dimension::Points(height))
    };
    let rows = list.rows(input, |index| {
        let id = list.row_id(&index.to_string());
        row(id).children((0..16).map(|i| {
            let cell = id.child(&i.to_string());
            button(cell, format!("{index}/{i}"), cell).with_constraints(fill(HEIGHT))
        }))
    });
    let content = column(PANEL.child("body"))
        .with_constraints(fill(SIZE.height + HEIGHT))
        .child(rows)
        .child(button(FOOTER, "Готово", FOOTER).with_constraints(fill(HEIGHT)));
    let (tree, _) = Widget::scroll_view(PANEL).render().child(content).build()?;
    let layout = layout_with_input_state(&tree, SIZE, input)?;
    Ok((tree, layout))
}

fn click(
    tree: &UiTree,
    layout: &UiLayout,
    input: &mut UiInputState,
    p: Point,
    expected: WidgetId,
) -> Result<(), UiError> {
    let press = handle_input(tree, layout, input, PointerInput::PrimaryDown(p))?;
    assert_eq!(press.target(), Some(expected));
    let release = handle_input(tree, layout, input, PointerInput::PrimaryUp(p))?;
    assert!(release.actions().contains(&UiAction::Clicked(expected)));
    Ok(())
}

fn main() -> Result<(), UiError> {
    let list = UniformList::new(
        TABLE,
        100_000,
        NonZeroU32::new(HEIGHT).unwrap(),
        SIZE.height,
    )?;
    let mut input = UiInputState::default();
    let (tree, layout) = mount(list, &mut input)?;
    let nodes = layout.paint_order().len();
    assert!(nodes <= 32 * 17 + 5);
    let first = list.row_id("0").child("0");
    click(&tree, &layout, &mut input, POINT, first)?;
    let mut samples = [0; 7];
    for sample in &mut samples {
        let start = Instant::now();
        for _ in 0..50 {
            click(&tree, &layout, &mut input, POINT, first)?;
        }
        *sample = start.elapsed().as_nanos() / 50;
    }
    samples.sort_unstable();
    println!("rows=100000 nodes={nodes} click_median_ns={}", samples[3]);

    let reply = handle_scroll_input(&tree, &layout, &mut input, POINT, i32::MIN)?;
    assert_eq!(reply.actions(), &[UiAction::Scrolled(TABLE)]);
    assert_eq!(input.scroll_offset(TABLE), 100_000 * HEIGHT - SIZE.height);
    assert_eq!(input.scroll_offset(PANEL), 0);
    let (tree, layout) = mount(list, &mut input)?;
    let bottom = Point::new(8, 1072);
    let bottom_cell = list.row_id("99999").child("0");
    click(&tree, &layout, &mut input, bottom, bottom_cell)?;
    handle_input(
        &tree,
        &layout,
        &mut input,
        PointerInput::PrimaryDown(bottom),
    )?;
    let reply = handle_scroll_input(&tree, &layout, &mut input, POINT, -36)?;
    assert_eq!(reply.actions(), &[UiAction::Scrolled(PANEL)]);
    assert_eq!(input.pressed(), None);
    let (tree, layout) = mount(list, &mut input)?;
    assert_eq!(input.scroll_offset(PANEL), HEIGHT);
    let up = handle_input(&tree, &layout, &mut input, PointerInput::PrimaryUp(bottom))?;
    assert!(!up.actions().contains(&UiAction::Clicked(FOOTER)));
    click(&tree, &layout, &mut input, bottom, FOOTER)?;
    println!(
        "table={} panel={} footer=ok",
        input.scroll_offset(TABLE),
        input.scroll_offset(PANEL)
    );
    Ok(())
}
