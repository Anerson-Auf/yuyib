use super::canvas::{BLUE, Canvas, VIOLET};
use crate::{
    features::levels::{Session, Tool},
    shared::ui::*,
};
use eframe::egui::*;
use mapkit::{
    Result,
    world::{Address, Portal},
};

fn label(at: &Address, n: usize) -> String {
    format!("{}   {},{}", short(&at.level, n), at.cell[0], at.cell[1])
}

fn link_row(ui: &mut Ui, index: usize, link: &Portal, selected: bool, suspended: bool) -> Response {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 51.), Sense::click());
    let p = ui.painter();
    if selected || response.hovered() {
        p.rect_filled(r, 4, if selected { SOFT } else { HOVER });
    }
    let at = r.left_center() + vec2(16., 0.);
    let color = if suspended {
        BAD
    } else if link.two_way {
        BLUE
    } else {
        VIOLET
    };
    p.circle_stroke(at, 11., Stroke::new(1.5, color));
    p.text(
        at,
        Align2::CENTER_CENTER,
        (index + 1).to_string(),
        title(if index >= 99 { 10. } else { 12. }),
        color,
    );
    let from = label(&link.from, if r.width() > 218. { 14 } else { 10 });
    let to = label(&link.to, if r.width() > 218. { 14 } else { 10 });
    let pos = at + vec2(20., 0.);
    let clip = p.with_clip_rect(
        p.clip_rect()
            .intersect(Rect::from_min_max(r.min, r.max - vec2(24., 0.))),
    );
    clip.text(
        pos - vec2(0., 10.),
        Align2::LEFT_CENTER,
        from,
        title(13.),
        TEXT,
    );
    clip.text(
        pos + vec2(0., 10.),
        Align2::LEFT_CENTER,
        to,
        body(13.),
        MUTED,
    );
    let direction = if suspended {
        "×"
    } else if link.two_way {
        "↔"
    } else {
        "→"
    };
    p.text(
        r.right_center() - vec2(12., 0.),
        Align2::CENTER_CENTER,
        direction,
        body(18.),
        color,
    );
    let text = format!(
        "{} {} {}",
        label(&link.from, 48),
        if suspended {
            "временно закрыт"
        } else {
            direction
        },
        label(&link.to, 48)
    );
    describe(ui, &response, &text, Some(selected));
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(text)
}

fn list(ui: &mut Ui, s: &mut Session, canvas: &mut Canvas) {
    let count = s.world().portals.len();
    let height = (ui.available_height() - 138.).max(60.);
    let mut list = ScrollArea::vertical()
        .id_salt("world.transfers")
        .max_height(height)
        .auto_shrink([false, false]);
    let row = 51. + ui.spacing().item_spacing.y;
    if std::mem::take(&mut s.reveal)
        && let Some(i) = s.selected
    {
        list = list.vertical_scroll_offset(((i as f32 + 0.5) * row - height * 0.5).max(0.));
    }
    let mut target = None;
    list.show_rows(ui, 51., count, |ui, range| {
        for i in range {
            let link = &s.world().portals[i];
            let key = (&link.from.level, link.from.cell);
            let row = ui
                .push_id(key, |ui| {
                    link_row(
                        ui,
                        i,
                        link,
                        s.selected == Some(i),
                        canvas.suspended.contains(&i),
                    )
                })
                .inner;
            if row.clicked() {
                target = Some((i, link.from.level == s.id()));
            }
        }
    });
    if let Some((i, arrival)) = target {
        s.focus(i, arrival);
        s.reveal = false;
        canvas.center = true;
    }
}

fn details(ui: &mut Ui, s: &mut Session, canvas: &mut Canvas) -> Result<()> {
    let Some(i) = s.selected else {
        if s.tool == Tool::Reach {
            small(
                ui,
                "Выберите переход в списке. При смене направления план обновится сразу.",
            );
        } else {
            small(ui, "Выберите переход в списке или на плане.");
        }
        return Ok(());
    };
    let Some(link) = s.world().portals.get(i) else {
        return Ok(());
    };
    let mut both = link.two_way;
    ui.horizontal(|ui| {
        caption(ui, &format!("ПЕРЕХОД {}", i + 1));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icon_button(ui, Icon::Trash, "Удалить переход   Delete", true).clicked()
            {
                return s.delete(i);
            }
            if icon_button(ui, Icon::Route, "Обратить направление", !both).clicked()
            {
                return s.reverse(i);
            }
            Ok(())
        })
        .inner
    })
    .inner?;
    if s.selected.is_none() {
        return Ok(());
    }
    if ui.checkbox(&mut both, "В обе стороны").changed() {
        s.toggle(i)?;
    }
    ui.horizontal(|ui| {
        let width = (ui.available_width() - ui.spacing().item_spacing.x) * 0.5;
        for (arrival, text) in [(false, "Откуда"), (true, "Куда")] {
            if ui.add_sized([width, 26.], Button::new(text)).clicked() {
                s.focus(i, arrival);
                canvas.center = true;
            }
        }
    });
    Ok(())
}

pub(super) fn links(ui: &mut Ui, s: &mut Session, canvas: &mut Canvas) -> Result<()> {
    ui.horizontal(|ui| {
        caption(ui, "ПЕРЕХОДЫ");
        ui.label(
            RichText::new(s.world().portals.len().to_string())
                .font(mono(12.))
                .color(DIM),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icon_button(
                ui,
                Icon::Plus,
                "Добавить двусторонний переход   B",
                s.world().levels.len() > 1,
            )
            .clicked()
            {
                s.change_tool(Tool::Both);
            }
        });
    });
    if s.world().portals.is_empty() {
        small(
            ui,
            "Выберите две клетки на разных этажах, чтобы связать их.",
        );
    } else {
        list(ui, s, canvas);
        divider(ui);
        details(ui, s, canvas)?;
    }
    Ok(())
}

pub(super) fn trip(ui: &mut Ui, s: &mut Session, canvas: &mut Canvas) -> Result<()> {
    if s.tool == Tool::Reach {
        return super::reach::panel(ui, s, canvas);
    }
    ui.horizontal(|ui| {
        caption(ui, "МАРШРУТ");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icon_button(ui, Icon::Close, "Убрать маршрут", s.world().route.is_some()).clicked()
            {
                return s.clear_route();
            }
            if icon_button(ui, Icon::Target, "Задать точки маршрута   P", true).clicked()
            {
                s.change_tool(Tool::Route);
            }
            Ok(())
        })
        .inner
    })
    .inner?;
    let valid = s.doc.plan().is_ok();
    let ink = if !valid {
        BAD
    } else if s.world().route.is_some() {
        GREEN
    } else {
        MUTED
    };
    ui.label(RichText::new(s.doc.summary()).font(title(15.)).color(ink));
    if s.world().route.is_none() {
        small(ui, "В режиме маршрута укажите начало и конец пути.");
        return Ok(());
    }
    let mut target = None;
    let levels = &s.world().levels;
    if valid {
        let visits = &canvas.visits;
        let height = ui.available_height();
        ScrollArea::vertical()
            .id_salt("world.visits")
            .max_height(height)
            .show_rows(ui, 25., visits.len(), |ui, range| {
                for i in range {
                    let v = &visits[i];
                    let (index, cell) = (v.floor, v.first);
                    let end = v.last;
                    let id = &levels[index].id;
                    let route = format!("{},{} → {},{}", cell[0], cell[1], end[0], end[1]);
                    ui.push_id((id, cell), |ui| {
                        let (r, row) =
                            ui.allocate_exact_size(vec2(ui.available_width(), 25.), Sense::click());
                        let p = ui.painter();
                        if row.hovered() {
                            p.rect_filled(r, 4, HOVER);
                        }
                        let x = r.left_center() + vec2(8., 0.);
                        if i > 0 {
                            p.line_segment([x, x - vec2(0., 17.)], Stroke::new(1., GREEN));
                        }
                        if i + 1 < visits.len() {
                            p.line_segment([x, x + vec2(0., 17.)], Stroke::new(1., GREEN));
                        }
                        p.circle_filled(x, 4.0, if index == s.floor { GOLD } else { GREEN });
                        let name = p.with_clip_rect(r.intersect(p.clip_rect()));
                        let width = p.layout_no_wrap(route.clone(), mono(12.), MUTED).size().x;
                        let clip = Rect::from_min_max(
                            r.min,
                            pos2((r.right() - width - 9.).max(r.left()), r.bottom()),
                        );
                        name.with_clip_rect(clip.intersect(name.clip_rect())).text(
                            x + vec2(12., 0.),
                            Align2::LEFT_CENTER,
                            short(id, 12),
                            title(13.),
                            TEXT,
                        );
                        p.text(
                            r.right_center() - vec2(3., 0.),
                            Align2::RIGHT_CENTER,
                            &route,
                            mono(12.),
                            MUTED,
                        );
                        let full = format!("{id} {route}");
                        describe(ui, &row, &full, Some(s.floor == index));
                        if row
                            .on_hover_text(full)
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked()
                        {
                            target = Some((index, cell));
                        }
                    });
                }
            });
    }
    if let Some((index, cell)) = target {
        s.change_tool(Tool::Select);
        s.switch(index);
        s.cursor = Some(cell);
        s.selected = None;
        canvas.center = true;
    }
    Ok(())
}
