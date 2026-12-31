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
    let compact = (204..270).contains(&vw) && vh >= 230;
    if !compact && (vw < 270 || vh < 159) {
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
    let max_lines = if compact {
        0
    } else if vh >= base + 4 * 24 + 64 {
        4
    } else {
        3
    };
    let lines = (vh.saturating_sub(base + 8) / 24).min(max_lines);
    let height = base + lines * 24;
    let width = if compact { vw - 12 } else { (vw - 16).min(348) };
    let top = (vh - height) / 2;
    let left = (vw - width) / 2;
    let inset = if compact { 8 } else { 16 };
    let inner = width - 2 * inset;
    root = root.child(panel(
        55,
        box_at(left, top, width, height),
        Color::rgba(6, 23, 37, 237),
    ));
    root = root.child(
        label(51, "Пауза", box_at(left, top + 4, width, 34), 25, TEXT)
            .with_caption(caption(25, CaptionAlign::Center)),
    );
    // Pausing suspends movement but keeps the destination and the meaning of Y.
    let has_route = game.status.target.is_some();
    let help = [
        (
            52,
            "WASD — шаг     1, 2, 3 — к маяку",
            "Стик — карта     A — выбрать",
        ),
        (
            53,
            "F — к герою     M — весь остров",
            match (has_route, lines) {
                (true, 4) => "X — мост     L3 — к герою",
                (true, _) => "X — мост     Y — точка",
                (false, _) => "X — мост     Y — разведка",
            },
        ),
        (
            54,
            "B — мост     Esc — продолжить",
            "LB/RB — меню     B — назад",
        ),
        if has_route {
            (
                60,
                "V — весь путь     Q — точка",
                "R3 — весь путь     Y — точка",
            )
        } else {
            (
                60,
                "E — разведка     C — авто",
                "L3 — к герою     Select — обзор",
            )
        },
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
    // The narrowest row leaves 64 px beside the 104 px toggle.
    let title = match (compact, title_width < full_title, game.pad_hints) {
        (true, _, false) => "Время · T",
        (true, _, true) => "Время · A",
        (_, true, false) => "Время  ·  T",
        (_, true, true) => "Время  ·  A",
        (_, false, false) => "Время суток  ·  T",
        (_, false, true) => "Время суток  ·  A",
    };
    let (title_size, offset) = if compact { (13, 3) } else { (15, 1) };
    let x = left + inset;
    root = root
        .child(panel(56, box_at(x, row - 6, inner, 1), BUTTON))
        .child(label(
            57,
            title,
            box_at(x, row + offset, title_width, 21),
            title_size,
            TEXT,
        ))
        .child(dial::automatic(
            game,
            box_at(x + inner - button, row, button, toggle_height),
        ))
        .child(dial::control(
            game,
            box_at(x, row + track_offset, inner, dial::HEIGHT),
        ));

    if show_slot {
        let margin = if compact { 8 } else { 12 };
        let col = (width - 2 * margin - gap) / 2;
        let row = top + height - slot_height;
        let slot = |id, text: &str, key, command, offset| {
            let caption = if game.pad_hints || width < 292 {
                text.to_owned()
            } else {
                format!("{text}  ·  {key}")
            };
            let button = action(
                id,
                caption,
                Command::Checkpoint(command),
                box_at(left + margin + offset, row, col, 32),
                BUTTON,
                TEXT,
            );
            if compact {
                button.with_accessible_label(format!("{text} игру. Клавиша {key}."))
            } else {
                button
            }
        };
        root = root
            .child(slot(SAVE, "Сохранить", "F5", SlotAction::Save, 0))
            .child(slot(LOAD, "Загрузить", "F9", SlotAction::Load, col + gap));
    }
    root
}
