//! A horizontal workspace on desktop; graph over a compact inspector on narrow screens.
use super::{
    control::*,
    inspector, modal,
    model::{Action::*, Board, Field},
    paint,
};
use yuyib::ui::{
    LayoutKind, Rect, Size, Widget,
    components::{Component, Element},
};

pub(super) const SIZE: Size = Size::new(1416, 820);

#[derive(Clone, Copy, Debug)]
pub(super) struct Areas {
    pub graph: Rect,
    pub detail: Rect,
    pub tools: Rect,
    pub footer: Rect,
    pub narrow: bool,
    pub tiny: bool,
}

pub(super) fn split(size: Size) -> Areas {
    let w = size.width as i32;
    let h = size.height as i32;
    let narrow = w < 910;
    let tiny = w < 272 || h < 400;
    let header = if w >= 910 {
        68
    } else if w >= 640 {
        54
    } else if h < 480 {
        42
    } else {
        84
    };
    let bottom = if w < 550 { 26 } else { 32 };
    let tools = if narrow { 36 } else { 44 };
    let side = if narrow { 0 } else { (w / 4).clamp(326, 392) };
    let dock = if narrow {
        (h * 40 / 100).clamp(256, 346)
    } else {
        0
    };
    let lower = h - bottom - dock;
    Areas {
        graph: rect(0, header, w - side, lower - header - tools),
        tools: rect(0, lower - tools, w - side, tools),
        footer: rect(0, h - bottom, w, bottom),
        detail: if narrow {
            rect(0, lower, w, dock)
        } else {
            rect(w - side, header, side, h - header - bottom)
        },
        narrow,
        tiny,
    }
}

fn mast(d: &mut Deck, b: &Board, w: i32, h: i32) {
    let playing = b.play.is_some();
    let compact = w < 640;
    d.panel(rect(0, 0, w, h), PANEL);
    d.panel(rect(0, h - 1, w, 1), LINE);
    if h > 42 {
        let mid = if compact { 21 } else { h / 2 };
        let left = if compact { 12 } else { 18 };
        for (i, len) in [7, 18, 31, 20, 10].into_iter().enumerate() {
            d.panel(
                rect(left + 5 * i as i32, mid - len / 2, 3, len),
                if i == 2 { GOLD } else { MINT },
            );
        }
        let subtitle = if b.input.is_none() {
            "Частота прилива"
        } else {
            b.file().id.as_str()
        };
        let title = if b.history.dirty() {
            format!("{subtitle}  •")
        } else {
            subtitle.to_owned()
        };
        let width = if w >= 910 {
            w - 660
        } else if compact {
            w - 132
        } else {
            w - 560
        };
        d.label(
            rect(left + 35, mid - if w >= 1100 { 25 } else { 13 }, width, 28),
            title,
            if w >= 1100 {
                21
            } else if compact {
                16
            } else {
                17
            },
            PAPER,
        );
        if w >= 1100 {
            d.label(
                rect(left + 36, mid + 4, width, 18),
                format!(
                    "ДИАЛОГИ     /     {} РЕПЛИК     /     {} СВЯЗЕЙ",
                    b.file().nodes.len(),
                    b.graph.layout.edges.len()
                ),
                12,
                MUTED,
            );
        }
    }
    let stacked = compact && h > 42;
    let single = compact && !stacked;
    let y = if stacked { 44 } else { h / 2 - 16 };
    let gap = if compact { 4 } else { 6 };
    let row = if compact { 31 } else { 35 };
    let total = if compact {
        w - 16
    } else if w < 910 {
        486
    } else {
        570
    };
    let x = if compact { 8 } else { w - total - 16 };
    let widths = if stacked {
        [0, 0, 22, 24, 26, 28]
    } else if single {
        [10, 10, 20, 12, 24, 24]
    } else if w < 910 {
        [17, 18, 13, 14, 19, 19]
    } else {
        [15, 16, 13, 14, 17, 25]
    };
    let slot = |i: usize| {
        if stacked && i < 2 {
            return rect(w - 76 + i as i32 * 36, 6, 32, 30);
        }
        let budget = total - (if stacked { 3 } else { 5 }) * gap;
        let before = widths[..i].iter().sum::<i32>();
        let offset = before * budget / 100;
        let at = x + offset + (i as i32 - if stacked { 2 } else { 0 }) * gap;
        rect(at, y, (before + widths[i]) * budget / 100 - offset, row)
    };
    d.named(
        12,
        slot(0),
        (if compact { "↶" } else { "Отменить" }, "Отменить"),
        Undo,
        Tone::Flat,
        !playing && b.history.can_undo(),
    );
    d.named(
        13,
        slot(1),
        (if compact { "↷" } else { "Повторить" }, "Повторить"),
        Redo,
        Tone::Flat,
        !playing && b.history.can_redo(),
    );
    d.named(
        11,
        slot(2),
        (if compact { "Поиск" } else { "Найти" }, "Найти"),
        Write(Field::Search),
        Tone::Normal,
        !playing,
    );
    d.named(
        16,
        slot(3),
        (if single { "+" } else { "+ Узел" }, "Добавить узел"),
        Write(Field::NewNode(None)),
        Tone::Active,
        !playing,
    );
    let play = if playing {
        "К правкам"
    } else {
        "Пройти"
    };
    d.named(
        14,
        slot(4),
        (
            if compact && playing {
                "Выйти"
            } else {
                play
            },
            play,
        ),
        Preview,
        if playing { Tone::Warn } else { Tone::Accent },
        true,
    );
    d.named(
        15,
        slot(5),
        (
            if compact {
                "Копия"
            } else if w < 910 {
                "Сохранить"
            } else {
                "Сохранить копию"
            },
            "Сохранить копию",
        ),
        Save,
        Tone::Normal,
        !playing,
    );
}

fn tools(d: &mut Deck, b: &Board, r: Rect) {
    let w = r.size.width as i32;
    let h = r.size.height as i32;
    let y = r.origin.y;
    d.panel(r, PANEL);
    d.panel(rect(0, y, w, 1), LINE);
    let t = y + (h - 28) / 2;
    let x = if w < 400 { 5 } else { 12 };
    d.named(
        40,
        rect(x, t, 30, 28),
        ("−", "Отдалить"),
        Zoom(-1),
        Tone::Normal,
        true,
    );
    d.label(
        rect(x + 36, t + 4, 50, 20),
        format!("{:.0}%", b.graph.cam.zoom * 100.),
        13,
        MUTED,
    );
    d.named(
        41,
        rect(x + 79, t, 30, 28),
        ("+", "Приблизить"),
        Zoom(1),
        Tone::Normal,
        true,
    );
    d.key(10, rect(x + 116, t, 82, 28), "Весь граф", Fit);
    if w >= 414 {
        d.key(42, rect(x + 204, t, 90, 28), "К реплике", Reveal);
    }
    if w >= 546 && b.play.is_none() {
        d.key(43, rect(x + 300, t, 94, 28), "Разложить", Arrange);
    }
    let hidden = b.graph.layout.reachable.iter().filter(|v| !**v).count();
    let summary = if hidden == 0 {
        format!("{:02} / {:02}", b.selected + 1, b.file().nodes.len())
    } else {
        format!("Вне пути  {hidden}")
    };
    let right = if w >= 414 { 111 } else { w - 210 };
    d.label(
        rect(w - right, t + 4, right - 4, 20),
        summary,
        13,
        if hidden > 0 { CORAL } else { MUTED },
    );
}

fn status(d: &mut Deck, b: &Board, r: Rect) {
    d.panel(r, SKY);
    let w = r.size.width as i32;
    let narrow = w < 640;
    let text = if !b.message.is_empty() {
        b.message.as_str()
    } else if b.linking.is_some() {
        "Выберите цель на карте   ·   Esc — отменить"
    } else if b.play.is_some() {
        "Пробный проход    ·    Цифра — ответ    ·    Esc — к правкам"
    } else if b.history.dirty() {
        "Есть правки    ·    Ctrl+S — сохранить копию"
    } else if narrow {
        "Потяните поле или карточку"
    } else {
        "Перетащите поле или карточку     ·     Колесо — масштаб     ·     Ctrl+F — найти     ·     F — к реплике"
    };
    let c = if b.warning {
        CORAL
    } else if !b.message.is_empty() {
        MINT
    } else if b.linking.is_some() || b.history.dirty() {
        GOLD
    } else {
        MUTED
    };
    d.label(
        rect(12, r.origin.y + (r.size.height as i32 - 19) / 2, w - 24, 20),
        text,
        13,
        c,
    );
}

pub(super) fn view(b: &mut Board, size: Size) -> Element<Trigger> {
    let mut d = Deck::new(b.revision);
    let areas = split(size);
    let w = size.width as i32;
    let h = size.height as i32;
    d.panel(rect(0, 0, w, h), SKY);
    if areas.tiny {
        d.label(
            rect(10, h / 2 - 13, w - 20, 28),
            "Увеличьте окно до 272 × 400",
            15,
            MUTED,
        );
    } else {
        let r = areas.graph;
        b.graph.resize([r.size.width as f64, r.size.height as f64]);
        let modal = b.confirm.is_some() || b.field.is_some();
        let lock = b.sheet.is_some() || b.reading;
        d.disabled = lock || modal;
        mast(&mut d, b, w, r.origin.y);
        let name = format!(
            "Граф диалога. Узел {} из {}. {}. Стрелки переключают узлы.",
            b.selected + 1,
            b.file().nodes.len(),
            b.file().nodes[b.selected].id
        );
        d.items.push(
            Widget::custom(CANVAS, LayoutKind::Absolute)
                .with_constraints(at(r))
                .with_accessible_label(accessible(&name).as_ref())
                .with_enabled(!d.disabled)
                .render(),
        );
        paint::labels(&mut d, b, r);
        tools(&mut d, b, areas.tools);
        d.disabled = modal;
        inspector::draw(&mut d, b, areas.detail, areas.narrow);
        status(&mut d, b, areas.footer);
    }
    d.disabled = false;
    modal::draw(&mut d, b, size);
    d.finish()
}
