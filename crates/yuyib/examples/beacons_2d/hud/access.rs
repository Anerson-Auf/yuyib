//! Keep announcements keyed to deliberate choices and discrete game events.
//! Neither pointer hover nor sub-tile movement changes accessible names.

use super::*;
use crate::{
    terrain::{self, Cell},
    tips::cell_name,
};

#[derive(Clone, Copy, Eq, PartialEq)]
pub struct Announcements {
    status: Status,
    order: crate::model::OrderKey,
    cursor: Cell,
    known: bool,
    pad: bool,
    time_step: u32,
    automatic: bool,
}

impl Announcements {
    // A rebuild for a new caption can wait for release. A button that
    // disappeared or changed availability must retire capture immediately.
    pub fn controls_changed(self, previous: Self) -> bool {
        let a = self.status;
        let b = previous.status;
        a.paused != b.paused
            || a.lit != b.lit
            || a.raised != b.raised
            || a.target != b.target
            || self.order != previous.order
    }

    pub fn from_game(game: &Game) -> Self {
        let cursor = game.map.cursor();
        Self {
            status: game.status,
            order: game.order_key(),
            cursor,
            known: game.fog.is_explored(cursor),
            pad: game.pad_hints,
            time_step: game.daylight.value(),
            automatic: game.automatic(),
        }
    }
}

pub(super) fn chart_widget(game: &Game, area: Rect) -> Widget {
    let cell = game.map.cursor();
    let location = cell_name(game, cell);
    let hint = if game.status.won() {
        "Остров освещён"
    } else if game.status.paused {
        "Пауза"
    } else if !game.fog.is_explored(cell) {
        "Сначала разведайте путь"
    } else if game.tiles[terrain::index(cell)].solid() || (cell == DRAWBRIDGE && game.status.raised)
    {
        "Сюда не пройти"
    } else if game.extending() && game.status.target == Some(cell) {
        "Это уже последняя точка"
    } else if game.extending() && game.route.waypoints().len() >= crate::model::MAX_WAYPOINTS {
        "В пути уже четыре точки"
    } else if game.extending() && game.pad_hints {
        "Стик для выбора, A для добавления точки"
    } else if game.extending() {
        "Стрелки для выбора, Enter для добавления точки"
    } else if game.pad_hints {
        "Стик для выбора, A для пути"
    } else {
        "Стрелки для выбора, Enter для пути"
    };
    game.map
        .widget()
        .with_enabled(!game.status.paused && !game.status.won())
        .with_constraints(at(area))
        .with_accessible_label(format!(
            "Карта острова. {location}. Столбец {}, строка {}. {hint}.",
            cell[0] + 1,
            cell[1] + 1,
        ))
}

pub(super) fn target_name(game: &Game, i: usize) -> String {
    let name = NAMES[i];
    if game.status.lit[i] {
        format!("{name}. Маяк горит")
    } else if game.status.target == Some(LIGHTS[i]) {
        format!("{name}. Текущая цель")
    } else if game.extending() && game.route.waypoints().len() >= crate::model::MAX_WAYPOINTS {
        format!("{name}. В пути уже четыре точки")
    } else if let Some(position) = game.route.waypoints().position(|p| p == LIGHTS[i]) {
        format!("{name}. Точка {} на пути", position + 1)
    } else if game.extending() {
        format!("{name}. Добавить точку маршрута")
    } else if game.pad_hints {
        format!("{name}. Идти к маяку, кнопка A")
    } else {
        format!("{name}. Идти к маяку, клавиша {}", i + 1)
    }
}

pub(super) fn live_notice(game: &Game, rect: Rect, size: u16, color: Color) -> Widget {
    let text = notice(game);
    let count = game.status.lit.iter().filter(|&&b| b).count();
    let target = match game.status.target {
        Some(cell) => {
            if let Some(i) = LIGHTS.iter().position(|&p| p == cell) {
                format!(" Цель — {}.", NAMES[i])
            } else {
                format!(" Цель — столбец {}, строка {}.", cell[0] + 1, cell[1] + 1)
            }
        }
        None => String::new(),
    };
    let mut spoken = format!("{text}.{target} Зажжено маяков {count} из 3.");
    let len = game.route.waypoints().len();
    if len > 1 {
        use std::fmt::Write;
        let _ = write!(spoken, " В пути {len} из {}.", crate::model::MAX_WAYPOINTS);
        for (i, cell) in game.route.waypoints().enumerate() {
            let _ = write!(spoken, " Точка {} — ", i + 1);
            if let Some(n) = LIGHTS.iter().position(|&p| p == cell) {
                let _ = write!(spoken, "{}.", NAMES[n]);
            } else {
                let _ = write!(spoken, "столбец {}, строка {}.", cell[0] + 1, cell[1] + 1);
            }
        }
    }
    let display = if rect.size.width < 190 {
        match text.as_str() {
            "Выберите следующую точку" => "Куда дальше?",
            "Точка добавлена" => "Добавлено",
            "В пути уже четыре точки" => "Лимит точек",
            "Это уже последняя точка" => "Уже в пути",
            "Сначала разведайте путь" => "Нужна разведка",
            other => other,
        }
    } else {
        &text
    };
    label(6, display, rect, size, color).with_accessible_label(spoken)
}
