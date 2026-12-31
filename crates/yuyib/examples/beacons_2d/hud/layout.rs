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
            .child(label(3, legend, box_at(18, h - 29, x - 180, 20), 14, MUTED))
            .child(bridge(status, box_at(x - 149, h - 35, 138, 30)));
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
                box_at(left, y - 24, width, 20),
                13,
                MUTED,
            ))
            .child(access::chart_widget(
                game,
                box_at(left, y, width, chart_height),
            ))
            .child(action(
                8,
                "К герою",
                Command::Focus,
                box_at(left, row, 122, 32),
                BUTTON,
                TEXT,
            ))
            .child(action(
                9,
                "Весь остров",
                Command::Overview,
                box_at(left + 130, row, 122, 32),
                BUTTON,
                TEXT,
            ))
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
        let block = (buttons - targets - 10).min(144);
        root = destinations(root, game, box_at(left, targets, width, block));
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
            root = root
                .child(access::live_notice(
                    game,
                    box_at(left, y + 5, width - 80, 25),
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
                ))
                .child(action(
                    8,
                    "К герою",
                    Command::Focus,
                    box_at(left, h - 78, (col - 4) / 2, 29),
                    BUTTON,
                    TEXT,
                ))
                .child(action(
                    9,
                    "Обзор",
                    Command::Overview,
                    box_at(left + (col - 4) / 2 + 4, h - 78, (col - 4) / 2, 29),
                    BUTTON,
                    TEXT,
                ))
                .child(bridge(status, box_at(left, h - 42, col, 32)));
            root = destinations(root, game, box_at(right, top, col, chart_height + 4));
            root = controls(root, game, box_at(right, h - 42, col, 32));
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
        let vw = view.width();
        let vh = view.height();
        root = root.child(panel(50, box_at(0, 0, vw, vh), Color::rgba(4, 13, 26, 145)));
        if vw >= 270 && vh >= 159 {
            let show_slot = vh >= 214;
            let height = if show_slot { 198 } else { 152 };
            let top = (vh - height) / 2 + 5;
            let width = vw.saturating_sub(16).min(348);
            let left = (vw - width) / 2;
            root = root.child(panel(
                55,
                box_at(left, top - 5, width, height),
                Color::rgba(6, 23, 37, 219),
            ));
            root = root.child(
                label(51, "Пауза", box_at(0, top, vw, 40), 27, TEXT)
                    .with_caption(caption(27, CaptionAlign::Center)),
            );
            let help = if game.pad_hints {
                [
                    "Стик — карта     A — выбрать",
                    "X — мост     Y — разведка",
                    "LB/RB — меню     B — назад",
                ]
            } else {
                [
                    "WASD — шаг     1, 2, 3 — к маяку",
                    "F — к герою     M — весь остров",
                    "B — мост     Esc — продолжить",
                ]
            };
            for (i, text) in help.into_iter().enumerate() {
                root = root.child(
                    label(
                        52 + i as u64,
                        text,
                        box_at(0, top + 53 + 26 * i as u32, vw, 23),
                        15,
                        TEXT,
                    )
                    .with_caption(caption(15, CaptionAlign::Center)),
                );
            }
            if show_slot {
                let col = (width - 32) / 2;
                let row = top + 147;
                root = root
                    .child(action(
                        SAVE,
                        if game.pad_hints {
                            "Сохранить"
                        } else {
                            "Сохранить  ·  F5"
                        },
                        Command::Checkpoint(SlotAction::Save),
                        box_at(left + 12, row, col, 32),
                        BUTTON,
                        TEXT,
                    ))
                    .child(action(
                        LOAD,
                        if game.pad_hints {
                            "Загрузить"
                        } else {
                            "Загрузить  ·  F9"
                        },
                        Command::Checkpoint(SlotAction::Load),
                        box_at(left + 20 + col, row, col, 32),
                        BUTTON,
                        TEXT,
                    ));
            }
        } else if vw > 110 && vh > 50 {
            root = root.child(
                label(51, "Пауза", box_at(0, vh / 2 - 20, vw, 40), 29, TEXT)
                    .with_caption(caption(29, CaptionAlign::Center)),
            );
        }
    }
    root
}
