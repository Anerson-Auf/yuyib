//! Прокрутка виртуального списка в собственном цикле приложения.

use std::{error::Error, num::NonZeroU32, time::Duration};

use yuyib_ui::{
    Point, Size, UiAction, UiError, UiInputState, UiLayout, UiScrollInertia, UiTree, WidgetId,
    advance_scroll,
    components::{UniformList, button, column},
    handle_scroll_input, layout_with_input_state,
};

const LIST: WidgetId = WidgetId::new(1);
const VIEWPORT: Size = Size::new(320, 120);

fn mount(list: UniformList, state: &mut UiInputState) -> Result<(UiTree, UiLayout), UiError> {
    let rows = list.rows(state, |index| {
        let name = format!("File {index}");
        button(list.row_id(&name), name, index)
    });
    let (tree, _) = column(WidgetId::new(2)).child(rows).build()?;
    let layout = layout_with_input_state(&tree, VIEWPORT, state)?;
    Ok((tree, layout))
}

fn main() -> Result<(), Box<dyn Error>> {
    let list = UniformList::new(LIST, 100_000, NonZeroU32::new(24).unwrap(), VIEWPORT.height)?;
    let mut state = UiInputState::default();
    state.set_scroll_inertia(Some(UiScrollInertia::new(Duration::from_millis(180), 240)?));
    let (tree, layout) = mount(list, &mut state)?;
    let reply = handle_scroll_input(&tree, &layout, &mut state, Point::new(8, 12), -72)?;
    assert_eq!(reply.actions(), &[UiAction::Scrolled(LIST)]);
    let (mut tree, mut layout) = mount(list, &mut state)?;
    let mut peak = list.range(&state).len();
    while state.scroll_inertia_target().is_some() {
        let reply = advance_scroll(&tree, &layout, &mut state, Duration::from_millis(16))?;
        if !reply.actions().is_empty() {
            (tree, layout) = mount(list, &mut state)?;
            peak = peak.max(list.range(&state).len());
        }
    }
    assert_eq!(state.scroll_offset(LIST), 144);
    assert!(peak <= 8);
    assert_eq!(layout.bounds(list.row_id("File 6")).unwrap().origin.y, 0);
    println!(
        "100 000 строк, смещение {} px, одновременно до {peak} строк",
        state.scroll_offset(LIST)
    );
    Ok(())
}
