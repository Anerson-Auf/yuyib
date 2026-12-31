use super::*;

pub(super) fn pause(
    mut root: Element<Command>,
    game: &Game,
    view: RenderViewport,
) -> Element<Command> {
    let vw = view.width();
    let vh = view.height();
    // Leave the island visible while the player previews the lighting.
    root = root.child(panel(50, box_at(0, 0, vw, vh), Color::rgba(4, 13, 26, 74)));
    if vw < 270 || vh < 159 {
        if vw > 110 && vh > 50 {
            root = root.child(
                label(51, "Пауза", box_at(0, vh / 2 - 20, vw, 40), 29, TEXT)
                    .with_caption(caption(29, CaptionAlign::Center)),
            );
        }
        return root;
    }

    let show_slot = vh >= 214;
    let slot_height = if show_slot { 44 } else { 0 };
    let clock_offset = 48;
    let toggle_height = 24;
    let track_offset = toggle_height + 6;
    let base = clock_offset + track_offset + dial::HEIGHT + 10 + slot_height;
    // Keep at least 32 points of the island above and below a fourth hint.
    let max_lines = if vh >= base + 4 * 24 + 64 { 4 } else { 3 };
    let lines = (vh.saturating_sub(base + 8) / 24).min(max_lines);
    let height = base + lines * 24;
    let width = (vw - 16).min(348);
    let top = (vh - height) / 2;
    let left = (vw - width) / 2;
    let inner = width - 32;
    root = root.child(panel(
        55,
        box_at(left, top, width, height),
        Color::rgba(6, 23, 37, 237),
    ));
    root = root.child(
        label(51, "Пауза", box_at(left, top + 4, width, 34), 25, TEXT)
            .with_caption(caption(25, CaptionAlign::Center)),
    );
    let help = [
        (
            52,
            "WASD — шаг     1, 2, 3 — к маяку",
            "Стик — карта     A — выбрать",
        ),
        (
            53,
            "F — к герою     M — весь остров",
            "X — мост     Y — разведка",
        ),
        (
            54,
            "B — мост     Esc — продолжить",
            "LB/RB — меню     B — назад",
        ),
        (60, "V — весь путь", "R3 — весь путь"),
    ];
    let size = if width < 304 { 13 } else { 15 };
    for (i, (id, keyboard, pad)) in help.into_iter().take(lines as usize).enumerate() {
        root = root.child(
            label(
                id,
                if game.pad_hints { pad } else { keyboard },
                box_at(left, top + 40 + 24 * i as u32, width, 21),
                size,
                TEXT,
            )
            .with_caption(caption(size, CaptionAlign::Center)),
        );
    }

    let row = top + clock_offset + lines * 24;
    // Reserve room for both full captions, including the longer "выкл" state.
    let full_title = 144;
    let full_button = 144;
    let gap = 8;
    let button = if inner >= full_title + gap + full_button {
        full_button
    } else {
        104
    };
    let title_width = inner - button - gap;
    let title = match (title_width < full_title, game.pad_hints) {
        (true, false) => "Время  ·  T",
        (true, true) => "Время  ·  A",
        (false, false) => "Время суток  ·  T",
        (false, true) => "Время суток  ·  A",
    };
    root = root
        .child(panel(56, box_at(left + 16, row - 6, inner, 1), BUTTON))
        .child(label(
            57,
            title,
            box_at(left + 16, row + 1, title_width, 21),
            15,
            TEXT,
        ))
        .child(dial::automatic(
            game,
            box_at(left + width - 16 - button, row, button, toggle_height),
        ))
        .child(dial::control(
            game,
            box_at(left + 16, row + track_offset, inner, dial::HEIGHT),
        ));

    if show_slot {
        let col = inner / 2;
        let row = top + height - slot_height;
        root = root
            .child(action(
                SAVE,
                if game.pad_hints || width < 292 {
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
                if game.pad_hints || width < 292 {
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
    root
}
