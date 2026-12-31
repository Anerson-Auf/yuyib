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
            || a.target.is_some() != b.target.is_some()
    }

    pub fn from_game(game: &Game) -> Self {
        let cursor = game.map.cursor();
        Self {
            status: game.status,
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
    let spoken = format!("{text}.{target} Зажжено маяков {count} из 3.");
    label(6, text, rect, size, color).with_accessible_label(spoken)
}
