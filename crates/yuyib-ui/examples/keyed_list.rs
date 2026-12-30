//! Проверка списка без окна. Только эталонная функция обходит все записи при сверке.
//! `cargo run -p yuyib-ui --example keyed_list`

use std::{num::NonZeroU32, time::Instant};
use yuyib_ui::{
    Point, Size, UiError, UiInputState, WidgetId,
    components::{Element, ListKeys, Navigation, UniformList, View, ViewState, button, column},
    handle_scroll_input,
};

const ROOT: WidgetId = WidgetId::new(1);
const LIST: WidgetId = WidgetId::new(2);
const COUNT: u64 = 120_001;
const SIZE: Size = Size::new(360, 117);

fn id(record: u64) -> WidgetId {
    WidgetId::new(1_000 + record)
}

#[derive(Clone, PartialEq)]
struct Catalog {
    order: ListKeys,
    row: NonZeroU32,
    selected: Option<WidgetId>,
}

impl View for Catalog {
    type Action = WidgetId;

    fn update(&mut self, action: WidgetId) {
        self.selected = Some(action);
    }

    fn render(&self, size: Size, state: &mut UiInputState) -> Result<Element<WidgetId>, UiError> {
        let list = UniformList::new(LIST, self.order.len(), self.row, size.height)?;
        let rows = list.keyed_rows(state, &self.order, |_, key| {
            button(key, format!("Запись {}", key.get() - 1_000), key)
        })?;
        Ok(column(ROOT).child(rows))
    }
}

fn replace(view: &mut ViewState<Catalog>, ids: &[WidgetId]) -> Result<(), UiError> {
    let order = ListKeys::new(ids.to_vec())?;
    view.update(|model| model.order = order)?;
    Ok(())
}

// Независимая сверка с полным набором. Вычисляем пересечение каждой строки
// с окном по ожидаемому ключу первой строки и числу скрытых пикселей.
fn compare(
    view: &ViewState<Catalog>,
    ids: &[WidgetId],
    first: WidgetId,
    within: u32,
    focused: WidgetId,
) {
    let start = ids.iter().position(|&key| key == first).unwrap();
    let row = view.model().row.get();
    let offset = u32::try_from(start).unwrap() * row + within;
    let layer = view.active();
    assert_eq!(layer.input().scroll_offset(LIST), offset);
    assert_eq!(layer.input().focused(), Some(focused));
    let height = i64::from(view.size().height);
    let mut visible = layer.visible_list_rows(LIST);
    for (index, &key) in ids.iter().enumerate() {
        let top = i64::try_from(index).unwrap() * i64::from(row) - i64::from(offset);
        let bottom = (top + i64::from(row)).min(height);
        let y = top.max(0);
        if bottom > y {
            let item = visible.next().unwrap();
            assert_eq!((item.id, item.index, item.count), (key, index, ids.len()));
            assert_eq!(item.focused, key == focused);
            assert_eq!(i64::from(item.bounds.origin.y), y);
            assert_eq!(i64::from(item.bounds.size.height), bottom - y);
            assert_eq!(item.bounds.size.width, view.size().width);
        }
    }
    assert!(visible.next().is_none());
    let bound = view.size().height.div_ceil(row) as usize + 6;
    assert!(layer.layout().paint_order().len() <= bound);
}

fn main() -> Result<(), UiError> {
    let mut ids = (0..COUNT).map(id).collect::<Vec<_>>();
    let start = Instant::now();
    let order = ListKeys::new(ids.clone())?;
    let indexed = start.elapsed();
    let model = Catalog {
        order,
        row: NonZeroU32::new(24).unwrap(),
        selected: None,
    };
    let mut view = ViewState::new(model, SIZE)?;
    view.route::<UiError>(|tree, layout, state| {
        Ok(vec![handle_scroll_input(
            tree,
            layout,
            state,
            Point::new(5, 5),
            -1_440_005,
        )?])
    })?;
    assert!(view.focus(id(60_001)));
    compare(&view, &ids, id(60_000), 5, id(60_001));
    let nodes = view.active().layout().paint_order().len();
    ids.insert(0, id(200_000));
    replace(&mut view, &ids)?;
    compare(&view, &ids, id(60_000), 5, id(60_001));
    ids.retain(|&key| key != id(5));
    replace(&mut view, &ids)?;
    compare(&view, &ids, id(60_000), 5, id(60_001));
    ids.reverse();
    replace(&mut view, &ids)?;
    compare(&view, &ids, id(60_002), 5, id(60_001));
    ids.retain(|key| key.get().is_multiple_of(2));
    replace(&mut view, &ids)?;
    assert!(!view.focus_list_row(LIST, id(60_001))?);
    compare(&view, &ids, id(60_002), 5, id(60_000));
    view.resize(Size::new(960, 222))?;
    for (row, within) in [(30, 6), (48, 10), (24, 5)] {
        view.update(|m| m.row = NonZeroU32::new(row).unwrap())?;
        compare(&view, &ids, id(60_002), within, id(60_000));
    }
    replace(&mut view, &[])?;
    assert_eq!(view.active().input().focused(), None);
    assert_eq!(view.active().input().scroll_offset(LIST), 0);
    assert!(!view.navigate_list(LIST, Navigation::Down)?);
    let all = (0..COUNT).map(id).collect::<Vec<_>>();
    replace(&mut view, &all)?;
    view.resize(SIZE)?;
    assert!(view.navigate_list(LIST, Navigation::Home)?);
    let start = Instant::now();
    let mut peak = nodes;
    for _ in 0..1_000 {
        assert!(view.navigate(Navigation::Down)?);
        peak = peak.max(view.active().layout().paint_order().len());
    }
    let elapsed = start.elapsed();
    assert_eq!(view.active().input().focused(), Some(id(1_000)));
    let before = view.active().input().scroll_offset(LIST);
    for (command, record, offset) in [
        (Navigation::PageDown, 1_004, before + 4 * 24),
        (Navigation::PageUp, 1_000, before),
    ] {
        assert!(view.navigate(command)?);
        assert_eq!(view.active().input().focused(), Some(id(record)));
        assert_eq!(view.active().input().scroll_offset(LIST), offset);
        peak = peak.max(view.active().layout().paint_order().len());
    }
    let revision = view.revision();
    assert!(!view.focus(id(95_831)));
    assert!(view.focus_list_row(LIST, id(95_831))?);
    assert_eq!(view.revision(), revision + 1);
    compare(&view, &all, id(95_827), 3, id(95_831));
    assert_eq!(view.model().selected, None);
    peak = peak.max(view.active().layout().paint_order().len());
    assert!(peak <= 11);
    println!(
        "records={COUNT} index={indexed:?} viewport=360x117 max_nodes={peak} steps=1000 elapsed={elapsed:?}"
    );
    Ok(())
}
