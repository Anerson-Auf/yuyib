use std::{cell::RefCell, num::NonZeroU32, rc::Rc};

use yuyib_app::ApplicationUi;
use yuyib_input::{UiDpiPolicy, WinitUiAdapter};
use yuyib_ui::{
    Color, ColorToken, Dimension, Insets, LayoutConstraints, Point, Rect, Size, UiError,
    UiInputState, Widget, WidgetId, WidgetStyle,
    components::{Element, UniformList, button, checkbox, column, row, toggle},
};
use yuyib_ui_render::{UiBorder, UiVisualStyle};

use super::model::{Command, Layers, name, number};

pub const SIZE: Size = Size::new(520, 558);
pub const LIST: WidgetId = WidgetId::new(5);
pub const STARS: WidgetId = WidgetId::new(3);
pub const SORT: WidgetId = WidgetId::new(4);
const ROOT: WidgetId = WidgetId::new(0);
const HEADING: WidgetId = WidgetId::new(1);
const TITLE: WidgetId = WidgetId::new(2);
const SEARCH: WidgetId = WidgetId::new(6);
const FOOTER: WidgetId = WidgetId::new(7);
const EMPTY: WidgetId = WidgetId::new(8);
const GAP: WidgetId = WidgetId::new(9);
const ROW: u32 = 34;
const LINE: u32 = 20;
const FIELD: u32 = 36;
const BLUE: Color = Color::rgb(104, 166, 255);
const GOLD: Color = Color::rgb(255, 215, 132);
const TEXT: Color = Color::rgb(225, 233, 246);
const MUTED: Color = Color::rgb(163, 180, 203);

pub fn ui(layers: Rc<RefCell<Layers>>) -> Result<ApplicationUi, Box<dyn std::error::Error>> {
    let adapter = WinitUiAdapter::new(UiDpiPolicy::PhysicalPixels)?;
    let visuals = UiVisualStyle::default()
        .with_scroll_thumb(Some(Color::rgba(132, 169, 219, 180)))
        .with_focus_outline(Some(UiBorder::new(BLUE, 2)?));
    Ok(
        ApplicationUi::from_components(adapter, SIZE, move |command, state, size| {
            let mut layers = layers.borrow_mut();
            layers.update(command)?;
            view(&layers, state, size)
        })?
        .with_visual_style(visuals),
    )
}

fn pad(size: Size) -> Insets {
    let edge = if size.width < 340 || size.height < 210 {
        8
    } else {
        14
    };
    let x = edge
        .max(size.width.saturating_sub(680) / 2)
        .min(size.width / 2);
    Insets {
        left: x,
        right: x,
        top: edge,
        bottom: edge,
    }
}

fn heading_height(size: Size) -> u32 {
    if size.height >= 142 && size.width >= 160 {
        42
    } else {
        0
    }
}

pub fn search(size: Size) -> Rect {
    let pad = pad(size);
    Rect {
        origin: Point::new(pad.left as i32, (pad.top + heading_height(size)) as i32),
        size: Size::new(size.width - pad.left - pad.right, FIELD),
    }
}

fn height(h: u32) -> LayoutConstraints {
    LayoutConstraints::auto()
        .with_width(Dimension::Fill)
        .with_height(Dimension::Points(h))
}

fn style(color: Color, h: u32, x: u32) -> WidgetStyle {
    let y = h.saturating_sub(LINE) / 2;
    WidgetStyle::default()
        .with_padding(Insets {
            left: x,
            right: x,
            top: y,
            bottom: y,
        })
        .with_foreground(ColorToken::Custom(color))
}

fn count(value: usize) -> String {
    if value < 1000 {
        return value.to_string();
    }
    format!("{} {:03}", value / 1000, value % 1000)
}

fn heading(model: &Layers, size: Size, width: u32) -> Element<Command> {
    let mut bar = row(HEADING)
        .with_constraints(height(heading_height(size)))
        .with_style(WidgetStyle::default().with_gap(6));
    let total = count(model.keys.len());
    if width >= 332 {
        let title = if width >= 392 {
            format!("СЛОИ    {total}")
        } else {
            total
        };
        bar = bar.child(
            Widget::label(TITLE, title)
                .with_constraints(height(32))
                .with_style(style(TEXT, 32, 0)),
        );
    }
    let favorites = if width >= 270 {
        let label = if model.only_stars {
            "★  Избранное"
        } else {
            "Избранное"
        };
        format!("{label}  {}", model.stars.len())
    } else if model.only_stars {
        format!("★  {}", model.stars.len())
    } else {
        format!("Избр. {}", model.stars.len())
    };
    let sort = if model.descending {
        "↓ Номер"
    } else {
        "↑ Номер"
    };
    let filter = if model.only_stars {
        style(GOLD, 32, 10).with_background(ColorToken::Custom(Color::rgb(63, 49, 32)))
    } else {
        style(MUTED, 32, 10).with_background(ColorToken::Custom(Color::rgb(30, 39, 54)))
    };
    let filter_width = if width < 332 {
        Dimension::Fill
    } else {
        Dimension::Points(164)
    };
    bar = bar.child(
        toggle(STARS, favorites, model.only_stars, Command::Favorites)
            .with_constraints(height(32).with_width(filter_width))
            .with_style(filter),
    );
    if width >= 212 {
        bar = bar.child(
            button(SORT, sort, Command::Reverse)
                .with_constraints(height(32).with_width(Dimension::Points(94)))
                .with_style(
                    style(BLUE, 32, 10).with_background(ColorToken::Custom(Color::rgb(24, 43, 69))),
                ),
        );
    }
    bar
}

fn item(model: &Layers, id: WidgetId, width: u32, even: bool) -> Element<Command> {
    let starred = model.stars.contains(&id);
    let star = if starred { '★' } else { '☆' };
    let (label, area) = name(id);
    let n = number(id);
    let caption = if width >= 360 {
        format!("{star}    {n:06}      {label}   ·   {area}")
    } else if width >= 212 {
        format!("{star}   {n:06}   {label}")
    } else if width >= 114 {
        format!("{star}   {n:06}")
    } else {
        n.to_string()
    };
    let (text, fill) = if starred {
        (GOLD, Color::rgb(42, 38, 34))
    } else if even {
        (TEXT, Color::rgb(24, 31, 43))
    } else {
        (TEXT, Color::rgb(20, 27, 38))
    };
    checkbox(id, caption, starred, move |value| Command::Star(id, value))
        .with_style(style(text, ROW, 10).with_background(ColorToken::Custom(fill)))
}

fn view(model: &Layers, state: &mut UiInputState, size: Size) -> Result<Element<Command>, UiError> {
    let insets = pad(size);
    let width = search(size).size.width;
    let footer = if size.height >= 206 && width >= 160 {
        34
    } else {
        0
    };
    let gap = 10;
    let available = size
        .height
        .saturating_sub(insets.top + insets.bottom + heading_height(size) + FIELD + gap + footer)
        .min(ROW * 240);
    let mut root = column(ROOT).with_style(WidgetStyle::default().with_padding(insets));
    if heading_height(size) != 0 {
        root = root.child(heading(model, size, width));
    }
    // The text field is painted before this transparent slot. A preview
    // must hide the hint even if the committed query is still empty.
    let hint = if width >= 288 {
        "Поиск по названию или номеру"
    } else {
        "Поиск"
    };
    let slot = if model.hint && width >= 100 {
        Widget::label(SEARCH, hint).with_style(style(MUTED, FIELD, 13))
    } else {
        Widget::spacer(SEARCH)
    };
    root = root
        .child(slot.with_constraints(height(FIELD)))
        .child(Widget::spacer(GAP).with_constraints(height(gap)));
    let empty = model.keys.is_empty();
    let list = UniformList::new(
        LIST,
        model.keys.len(),
        NonZeroU32::new(ROW).unwrap(),
        if empty { 0 } else { available },
    )?;
    root = root.child(list.keyed_rows(state, &model.keys, |index, id| {
        item(model, id, width, index % 2 == 0)
    })?);
    if empty && available != 0 {
        let message = if width >= 352 && model.only_stars {
            "Нет совпадений. Отключите «Избранное»."
        } else if width >= 312 {
            "Ничего не найдено. Измените запрос."
        } else {
            "Нет совпадений"
        };
        root = root.child(
            Widget::label(EMPTY, message)
                .with_constraints(height(available))
                .with_style(style(MUTED, ROW, 8)),
        );
    }
    if footer > 0 {
        let help = if empty && width >= 270 {
            "Tab   к фильтрам     Esc   отмена"
        } else if empty {
            "Esc   отмена правки"
        } else if width >= 456 {
            "Tab   смена фокуса     ↑ ↓   выбор     Пробел   в избранное"
        } else if width >= 272 {
            "↑ ↓   выбор     Пробел   в избранное"
        } else {
            "↑ ↓   выбор слоя"
        };
        let color = if model.notice.is_some() { GOLD } else { MUTED };
        root = root.child(
            Widget::label(FOOTER, model.notice.unwrap_or(help))
                .with_constraints(height(footer))
                .with_style(style(color, footer, 0)),
        );
    }
    Ok(root)
}
