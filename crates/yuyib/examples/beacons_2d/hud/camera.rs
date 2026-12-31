//! Fit the route and the island separately when the chart is wide enough.
//! At phone width, M / Select still reset the map during a trip.
use super::*;

pub(super) fn camera_controls(root: Element<Command>, game: &Game, area: Rect) -> Element<Command> {
    let w = area.size.width;
    let [x, y] = [area.origin.x as u32, area.origin.y as u32];
    let h = area.size.height;
    let travelling = game.status.target.is_some();
    let wide = w >= 210;
    let button = |id, title, command, offset, width| {
        action(
            id,
            title,
            command,
            box_at(x + offset, y, width, h),
            BUTTON,
            TEXT,
        )
    };
    if travelling && wide {
        let first = (w - 12) / 3;
        let second = first - 6;
        let third = first + second + 12;
        return root
            .child(button(8, "К герою", Command::Focus, 0, first))
            .child(
                button(
                    9,
                    if second >= 70 {
                        "Весь путь"
                    } else {
                        "Путь"
                    },
                    Command::FramePath,
                    first + 6,
                    second,
                )
                .with_accessible_label("Показать весь путь"),
            )
            .child(
                button(
                    ISLAND,
                    if w >= 240 {
                        "Весь остров"
                    } else {
                        "Остров"
                    },
                    Command::Overview,
                    third,
                    w - third,
                )
                .with_accessible_label("Показать весь остров"),
            );
    }
    let gap = if wide { 8 } else { 4 };
    let side = (w - gap) / 2;
    let (text, command, label) = if travelling {
        ("Путь", Command::FramePath, "Показать весь путь")
    } else {
        (
            if wide {
                "Весь остров"
            } else {
                "Обзор"
            },
            Command::Overview,
            "Показать весь остров",
        )
    };
    root.child(button(8, "К герою", Command::Focus, 0, side))
        .child(button(9, text, command, side + gap, w - gap - side).with_accessible_label(label))
}
