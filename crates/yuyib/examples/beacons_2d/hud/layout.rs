use super::*;

pub const SIZE: Size = Size::new(1152, 704);
const SIDE: u32 = 288;
const STRIP: u32 = 40;

fn side(size: Size) -> bool {
    size.width >= 730 && size.height >= 490
}

fn dashboard(size: Size) -> u32 {
    if size.width >= 284 && size.height >= 344 {
        size.height.clamp(520, 660) / 3
    } else if size.height >= 120 && size.width >= 112 {
        42
    } else {
        0
    }
}

pub fn viewport(size: Size) -> RenderViewport {
    let (w, h) = if side(size) {
        (size.width - SIDE, size.height - STRIP)
    } else {
        (size.width, size.height.saturating_sub(dashboard(size)))
    };
    RenderViewport::new(0, 0, w.max(1), h.max(1)).expect("nonempty viewport")
}

pub(super) fn view(game: &Game, size: Size) -> Element<Command> {
    let mut root: Element<Command> = Widget::container(WidgetId::new(0), LayoutKind::Absolute)
        .with_constraints(
            LayoutConstraints::auto()
                .with_width(Dimension::Fill)
                .with_height(Dimension::Fill),
        )
        .render();
    let view = viewport(size);
    let status = game.status;
    let editing = game.moving();
    let count = status.lit.iter().filter(|&&b| b).count();
    let color = if status.won() || status.paused {
        GOLD
    } else {
        MINT
    };
    let (w, h) = (size.width, size.height);
    if side(size) {
        let x = w - SIDE;
        let left = x + 18;
        let width = SIDE - 36;
        let art = if h >= 620 { 96 } else { 0 };
        let top = art + 11;
        let y = top + 99;
        let chart_height = (h - y - 252).min(168);
        let row = y + chart_height + 8;
        let targets = row + 77;
        let buttons = h - 55;
        let legend = if status.won() && game.pad_hints {
            "LB/RB — кнопки     Start — заново"
        } else if status.won() {
            "M — весь остров     R — заново"
        } else if status.paused && game.pad_hints {
            "A — выбор     Start — продолжить"
        } else if status.paused {
            "Esc — продолжить     F5 / F9 — слот"
        } else if editing {
            route_legend(game, x - 387)
        } else if game.pad_hints && view.width() >= 620 {
            "Стик — карта     A — выбрать     LB/RB — кнопки     Start — пауза"
        } else if game.pad_hints {
            "A — выбор     Start — пауза"
        } else if view.width() >= 730 {
            "Клик — идти      Перетащить — обзор      Колесо — масштаб      Esc — стоп / пауза"
        } else if view.width() >= 555 {
            "Клик — идти      Колесо — масштаб      Esc — стоп / пауза"
        } else {
            "Клик — идти      Esc — стоп / пауза"
        };
        root = root
            .child(panel(1, box_at(x, 0, SIDE, h), PANEL))
            .child(panel(
                2,
                box_at(0, h - STRIP, x, STRIP),
                Color::rgb(14, 35, 48),
            ))
            .child(bridge(status, box_at(x - 149, h - 35, 138, 30)));
        if !legend.is_empty() {
            let width = x - if editing { 387 } else { 180 };
            root = root.child(label(3, legend, box_at(18, h - 29, width, 20), 14, MUTED));
        }
        if art > 0 {
            root = root.child(
                Widget::image(WidgetId::new(4), BANNER)
                    .with_constraints(at(box_at(x, 0, SIDE, art))),
            );
        }
        root = root
            .child(label(
                5,
                "Дальний свет",
                box_at(left, top, width, 36),
                26,
                TEXT,
            ))
            .child(access::live_notice(
                game,
                box_at(left, top + 40, width, 25),
                16,
                color,
            ))
            .child(label(
                7,
                "КАРТА ОСТРОВА",
                box_at(left, y - 24, width - 72, 20),
                13,
                MUTED,
            ))
            .child(access::chart_widget(
                game,
                box_at(left, y, width, chart_height),
            ));
        root = camera_controls(root, game, box_at(left, row, width, 32))
            .child(label(
                11,
                "МАЯКИ",
                box_at(left, targets - 26, 130, 21),
                13,
                MUTED,
            ))
            .child(
                label(
                    12,
                    format!("{count} / 3"),
                    box_at(left + 136, targets - 28, width - 136, 23),
                    15,
                    GOLD,
                )
                .with_caption(caption(15, CaptionAlign::Right)),
            );
        if !status.paused && (game.automatic() || game.daylight.value() != 48) {
            root = root.child(
                label(
                    59,
                    dial::clock(game),
                    box_at(left + width - 68, y - 25, 68, 21),
                    15,
                    GOLD,
                )
                .with_caption(caption(15, CaptionAlign::Right)),
            );
        }
        let block = (buttons - targets - 10).min(144);
        root = destinations(root, game, box_at(left, targets, width, block));
        if editing {
            root = waypoints::tools(root, game, box_at(x - 361, h - 35, 204, 30));
        }
        root = controls(root, game, box_at(left, buttons, width, 37));
    } else {
        let dock = dashboard(size);
        let y = h - dock;
        if dock > 0 {
            root = root.child(panel(1, box_at(0, y, w, dock), PANEL));
        }
        if dock > 42 {
            let width = w.min(640);
            let left = (w - width) / 2 + 10;
            let col = (width - 30) / 2;
            let right = left + col + 10;
            let top = y + 35;
            let chart_height = dock - 85;
            let tools_x = right + col - 166;
            let message_width = if editing {
                tools_x - left - 6
            } else {
                width - 80
            };
            root = root
                .child(access::live_notice(
                    game,
                    box_at(left, y + 5, message_width, 25),
                    15,
                    color,
                ))
                .child(
                    label(
                        12,
                        format!("{count} / 3"),
                        box_at(right + col - 52, y + 5, 52, 25),
                        15,
                        GOLD,
                    )
                    .with_caption(caption(15, CaptionAlign::Right)),
                )
                .child(access::chart_widget(
                    game,
                    box_at(left, top, col, chart_height - 33),
                ));
            root = camera_controls(root, game, box_at(left, h - 78, col, 29))
                .child(bridge(status, box_at(left, h - 42, col, 32)));
            root = destinations(root, game, box_at(right, top, col, chart_height + 4));
            if editing {
                root = waypoints::tools(root, game, box_at(tools_x, y + 4, 108, 27));
            }
            root = controls(root, game, box_at(right, h - 42, col, 32));
        } else if dock > 0 && editing {
            root = waypoints::compact(root, game, box_at(0, y, w, dock));
        } else if dock > 0 {
            let button = (w / 2).clamp(96, 160);
            if w > button + 60 {
                root = root.child(access::live_notice(
                    game,
                    box_at(10, y + 10, w - button - 24, 21),
                    13,
                    color,
                ));
            }
            root = controls(root, game, box_at(w - button - 6, y + 5, button, 32));
        }
    }
    if status.paused {
        root = pause(root, game, view);
    }
    root
}

fn route_legend(game: &Game, width: u32) -> &'static str {
    match (game.status.appending, game.pad_hints, width) {
        (_, _, 0..=96) => "",
        (true, true, 280..) => "A — добавить точку     B — отмена",
        (true, false, 300..) => "Клик — добавить точку     Esc — отмена",
        (true, true, _) => "B — отмена",
        (true, false, _) => "Esc — отмена",
        (false, true, 340..) => "Y — добавить     R3 — весь путь     B — стоп",
        (false, true, _) => "Y — точка",
        (false, false, 410..) => "Shift + клик — добавить     V — весь путь     Esc — стоп",
        (false, false, 195..) => "Shift + клик — добавить",
        (false, false, _) => "Q — точка",
    }
}
