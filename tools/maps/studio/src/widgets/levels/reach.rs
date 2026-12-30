use super::canvas::Canvas;
use crate::{features::levels::Session, shared::ui::*};
use eframe::egui::*;
use mapkit::world::{FloorReach, WorldReach};

const ISLAND: Color32 = Color32::from_rgb(124, 54, 59);

pub(super) fn floor_color(field: &FloorReach, max: usize, cell: [u32; 2]) -> Color32 {
    let Some(distance) = field.distance(cell) else {
        return ISLAND;
    };
    let t = distance as f32 / max.max(1) as f32;
    Color32::from_rgb(
        29 + (12. * t) as u8,
        131 - (69. * t) as u8,
        109 + (6. * t) as u8,
    )
}

pub(super) fn status(s: &Session, cell: Option<[u32; 2]>) -> String {
    let Some(report) = &s.coverage else {
        return "Выберите цель на свободной клетке. Маршрут не изменится".into();
    };
    if let Some(c) = cell
        && s.active().walkable(c)
    {
        if report
            .blocked
            .iter()
            .any(|a| a.level == s.id() && a.cell == c)
        {
            return "Временно закрыто. Shift и щелчок откроют клетку".into();
        }
        return match report.levels[s.floor].distance(c) {
            None => "Отсюда нет пути к цели".into(),
            Some(0) => "Цель проверки".into(),
            Some(n) => format!("Шагов до цели    {n}"),
        };
    }
    "Светлее там, где путь короче. Штриховка означает, что пути нет".into()
}

fn first_island(report: &WorldReach, floor: usize) -> Option<(usize, [u32; 2])> {
    (0..report.levels.len())
        .map(|i| (floor + i) % report.levels.len())
        .find_map(|i| report.levels[i].first_unreachable.map(|cell| (i, cell)))
}

pub(super) fn panel(ui: &mut Ui, s: &mut Session, canvas: &mut Canvas) -> mapkit::Result<()> {
    caption(ui, "ПУТЬ К ЦЕЛИ");
    let Some(r) = &s.coverage else {
        small(
            ui,
            "Щёлкните по полу. План покажет, из каких комнат можно попасть в эту клетку через доступные переходы.",
        );
        return Ok(());
    };
    let floor = &r.levels[s.floor];
    let color = if r.complete() { GREEN } else { TEXT };
    ui.label(
        RichText::new(format!("{} из {} клеток", r.reachable, r.walkable))
            .font(title(16.))
            .color(color),
    );
    small(
        ui,
        &format!("На этаже    {} из {}", floor.reachable, floor.walkable),
    );
    let lost = r.walkable - r.reachable;
    let first = first_island(r, s.floor);
    let farthest = floor.farthest.map(|c| (s.floor, c));
    let goal = s
        .world()
        .index(&r.goal.level)
        .ok()
        .map(|i| (i, r.goal.cell));
    let mut focus = None;
    let [x, y] = r.goal.cell;
    let label = format!("{}    {x},{y}", short(&r.goal.level, 8));
    if button(ui, Icon::Target, &label, ui.available_width(), false, true)
        .on_hover_text(format!("К цели на этаже {}    {x},{y}", r.goal.level))
        .clicked()
    {
        focus = goal;
    }
    if first.is_some() {
        if button(
            ui,
            Icon::Warn,
            &format!("Без пути    {lost}"),
            ui.available_width(),
            false,
            true,
        )
        .on_hover_text("Показать первую клетку без пути на этом или следующем этаже")
        .clicked()
        {
            focus = first;
        }
    } else if let Some(n) = floor.max_steps
        && button(
            ui,
            Icon::Route,
            &format!("Макс. шагов    {n}"),
            ui.available_width(),
            false,
            true,
        )
        .on_hover_text("Показать самую дальнюю клетку этажа")
        .clicked()
    {
        focus = farthest;
    }
    if r.blocked.is_empty() {
        small(ui, "Shift и щелчок закрывают клетку");
    } else if button(
        ui,
        Icon::Undo,
        &format!("Открыть все    {}", r.blocked.len()),
        ui.available_width(),
        false,
        true,
    )
    .on_hover_text("Снять все временные препятствия на всех этажах")
    .clicked()
    {
        s.clear_obstacles()?;
    }
    if let Some((index, cell)) = focus {
        s.switch(index);
        s.cursor = Some(cell);
        canvas.center = true;
    }
    Ok(())
}
