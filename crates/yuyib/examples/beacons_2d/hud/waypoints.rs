//! Route editing in the strip beside the bridge, above the map or in a 42 px dock.
use super::*;
use crate::model::MAX_WAYPOINTS;

fn append(game: &Game, rect: Rect) -> Element<Command> {
    let count = game.route.waypoints().len();
    let choosing = game.status.appending;
    let full = count >= MAX_WAYPOINTS;
    let wide = rect.size.width >= 104;
    let (text, name, bg, fg) = if choosing {
        let cancel = if game.pad_hints { "B" } else { "Escape" };
        let text = if wide {
            format!("Отмена  {count}/{MAX_WAYPOINTS}")
        } else if rect.size.width >= 60 {
            "Отмена".to_owned()
        } else {
            "×".to_owned()
        };
        (
            text,
            format!(
                "Отменить выбор точки маршрута. {cancel}. В маршруте {count} из {MAX_WAYPOINTS} точек"
            ),
            GOLD,
            INK,
        )
    } else if full {
        let prefix = if wide { "Лимит  " } else { "" };
        (
            format!("{prefix}{count}/{MAX_WAYPOINTS}"),
            format!("Добавить точку маршрута. Достигнут лимит в {MAX_WAYPOINTS} точки"),
            BUTTON,
            MUTED,
        )
    } else {
        let key = if game.pad_hints {
            "кнопка Y"
        } else {
            "клавиша Q"
        };
        let prefix = if wide { "+ Точка  " } else { "+" };
        (
            format!("{prefix}{count}/{MAX_WAYPOINTS}"),
            format!("Добавить точку маршрута, {key}. В маршруте {count} из {MAX_WAYPOINTS} точек"),
            TARGET,
            MINT,
        )
    };
    action(APPEND, text, Command::Append, rect, bg, fg)
        .with_accessible_label(name)
        .with_enabled(choosing || !full)
}

/// Add the two editing actions to a strip at least 72 logical pixels wide.
pub(super) fn tools(root: Element<Command>, game: &Game, area: Rect) -> Element<Command> {
    let [x, y] = [area.origin.x as u32, area.origin.y as u32];
    let (w, h) = (area.size.width, area.size.height);
    let undo = ((w - 4) * 2 / 5).clamp(28, 76);
    let enabled = game.route.waypoints().len() > 1;
    root.child(append(game, box_at(x, y, w - undo - 4, h)))
        .child(
            action(
                UNDO,
                if undo >= 64 { "Убрать" } else { "−1" },
                Command::Undo,
                box_at(x + w - undo, y, undo, h),
                BUTTON,
                if enabled { TEXT } else { MUTED },
            )
            .with_accessible_label("Убрать последнюю точку маршрута. Backspace")
            .with_enabled(enabled),
        )
}

/// Outer bounds in the logical world viewport, excluding the dock below it.
/// Use the same rectangle to keep world gestures out of the map and its frame.
pub(super) fn picker_bounds(width: u32, height: u32) -> Rect {
    // Both the frame and the inset chart use the island's 42:28 aspect ratio.
    let units = (width.min(210) / 3).min(height / 2);
    let (w, h) = (3 * units, 2 * units);
    box_at((width - w) / 2, height - h, w, h)
}

/// Fill the compact dock (at least 112 × 42) while a route is active.
pub(super) fn compact(mut root: Element<Command>, game: &Game, area: Rect) -> Element<Command> {
    let w = area.size.width;
    if game.status.appending {
        let frame = picker_bounds(w, area.origin.y as u32);
        let bounds = box_at(
            frame.origin.x as u32 + 3,
            frame.origin.y as u32 + 2,
            frame.size.width - 6,
            frame.size.height - 4,
        );
        root = root
            .child(panel(44, frame, PANEL))
            .child(access::chart_widget(game, bounds));
    }
    let x = area.origin.x as u32 + 4;
    let y = area.origin.y as u32 + 5;
    let stop = if w >= 252 { 48 } else { 0 };
    let pause = if w - stop >= 220 { 52 } else { 28 };
    let pause_x = x + w - 8 - pause;
    let end = pause_x - 4 - stop;
    // Reserve the same space before and after Append. A second click must
    // cancel the picker, never land on a newly mounted destination.
    let reserve = match w {
        204.. => 3 * (24 + 4),
        160..204 => 48,
        _ => 0,
    };
    let strip = (end - x - reserve).min(204);
    let mut free = end - x - strip;
    if game.status.appending && w >= 204 {
        let stride = (free / 3).min(36);
        free -= 3 * stride;
        for (i, cell) in LIGHTS.into_iter().enumerate() {
            let lit = game.status.lit[i];
            let (text, bg, fg) = if lit {
                ("✓".to_owned(), PANEL, GOLD)
            } else if game.status.target == Some(cell) {
                ("→".to_owned(), TARGET, MINT)
            } else {
                ((i + 1).to_string(), BUTTON, TEXT)
            };
            root = root.child(
                action(
                    VISIT + i as u64,
                    text,
                    Command::Visit(i),
                    box_at(x + free + i as u32 * stride, y, stride - 4, 32),
                    bg,
                    fg,
                )
                .with_caption(caption(13, CaptionAlign::Center))
                .with_accessible_label(access::target_name(game, i))
                .with_enabled(!lit),
            );
        }
    }
    if free >= 48 {
        root = root.child(access::live_notice(
            game,
            box_at(x, y + 6, free - 4, 20),
            13,
            MINT,
        ));
    }
    root = tools(root, game, box_at(end - strip, y, strip, 32));
    if stop > 0 {
        root = root.child(action(
            32,
            "Стоп",
            Command::Stop,
            box_at(end + 4, y, 44, 32),
            BUTTON,
            TEXT,
        ));
    }
    root.child(
        action(
            PAUSE,
            if pause == 28 { "II" } else { "Пауза" },
            Command::Pause,
            box_at(pause_x, y, pause, 32),
            BUTTON,
            TEXT,
        )
        .with_accessible_label("Пауза"),
    )
}
