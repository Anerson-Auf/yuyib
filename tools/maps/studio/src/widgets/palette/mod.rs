use crate::{
    features::edits::{Editor, Plane, Tool},
    shared::ui::*,
};
use eframe::egui::*;

pub enum AtlasAction {
    Open,
    Compose,
}

pub fn show(ui: &mut Ui, ed: &mut Editor, texture: TextureId) -> Option<AtlasAction> {
    let mut action = None;
    let compact = ui.available_height() < 668.;
    ScrollArea::vertical()
        .id_salt("palette")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(4., if compact { 1. } else { 3. });
            caption(ui, "ИНСТРУМЕНТЫ");
            ui.add_space(if compact { 2. } else { 5. });
            for (tool, name, key) in Tool::shortcuts() {
                let icon = match tool {
                    Tool::Select => Icon::Select,
                    Tool::Brush => Icon::Brush,
                    Tool::Erase => Icon::Erase,
                    Tool::Fill => Icon::Fill,
                    Tool::Rect => Icon::Rect,
                    Tool::Pan => Icon::Hand,
                    Tool::Region => Icon::Region,
                    Tool::Route => Icon::Route,
                };
                let (r, response) = ui.allocate_exact_size(
                    vec2(ui.available_width(), if compact { 26. } else { 34. }),
                    Sense::click(),
                );
                let active = ed.tool == tool;
                let col = if active { GOLD } else { TEXT };
                if response.clicked() {
                    ed.set_tool(tool)
                }
                let p = ui.painter();
                if active || response.hovered() {
                    p.rect_filled(r, 5, if active { TINT } else { SOFT });
                }
                describe(ui, &response, name, Some(active));
                glyph(
                    p,
                    r.left_center() + vec2(20., 0.),
                    icon,
                    if active { GOLD } else { MUTED },
                );
                p.text(
                    r.left_center() + vec2(40., 0.),
                    Align2::LEFT_CENTER,
                    name,
                    if active { title(14.) } else { body(14.) },
                    col,
                );
                p.text(
                    r.right_center() - vec2(11., 0.),
                    Align2::RIGHT_CENTER,
                    key,
                    mono(13.),
                    if active { GOLD } else { DIM },
                );
                let hint = match tool {
                    Tool::Select => "Выберите точку и потяните мышью",
                    Tool::Brush => "Рисуйте левой кнопкой. Правая кнопка стирает",
                    Tool::Erase => "Удаляйте содержимое активного слоя",
                    Tool::Rect => "Зажмите кнопку в одном углу и тяните к противоположному",
                    Tool::Fill => "Заполните или очистите связанную область активного слоя",
                    Tool::Pan => "Тяните мышью. Также работает средняя кнопка или пробел",
                    Tool::Region => "Обведите клетки. Ctrl+C копирует, Ctrl+V показывает вставку",
                    Tool::Route => "Укажите две клетки. Стены и пропуски пола закрывают путь. ПКМ сбрасывает маршрут",
                };
                response
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(hint);
            }
            ui.add_space(if compact { 1. } else { 9. });
            divider(ui);
            ui.add_space(if compact { 1. } else { 7. });
            caption(ui, "СЛОИ");
            ui.add_space(if compact { 2. } else { 5. });
            for plane in [Plane::Points, Plane::Walls, Plane::Floor] {
                let active = ed.plane == plane;
                let shown = ed.visible[plane.index()];
                let (r, _) = ui.allocate_exact_size(
                    vec2(ui.available_width(), if compact { 33. } else { 41. }),
                    Sense::hover(),
                );
                let eye = Rect::from_center_size(r.right_center() - vec2(17., 0.), vec2(30., 33.));
                let sel = ui.interact(
                    Rect::from_min_max(r.min, pos2(eye.left(), r.bottom())),
                    ui.scope_id().with(("layer", plane.index())),
                    Sense::click(),
                );
                let toggle = ui.interact(
                    eye,
                    ui.scope_id().with(("eye", plane.index())),
                    Sense::click(),
                );
                if sel.clicked() {
                    ed.set_plane(plane)
                }
                if toggle.clicked() {
                    ed.toggle(plane)
                }
                let p = ui.painter();
                if active || sel.hovered() {
                    p.rect_filled(r, 5, if active { HOVER } else { SOFT });
                }
                if active {
                    p.rect_stroke(
                        r,
                        5,
                        Stroke::new(1., Color32::from_rgb(74, 86, 99)),
                        StrokeKind::Inside,
                    );
                }
                describe(ui, &sel, plane.title(), Some(active));
                describe(
                    ui,
                    &toggle,
                    &format!("Видимость слоя {}", plane.title()),
                    Some(shown),
                );
                let swatch =
                    Rect::from_center_size(r.left_center() + vec2(21., 0.), vec2(24., 24.));
                if plane == Plane::Points {
                    p.rect_filled(swatch, 3, INPUT);
                    glyph(p, swatch.center(), Icon::Target, GOLD);
                } else {
                    let u = if plane == Plane::Floor { 0. } else { 0.5 };
                    p.image(
                        texture,
                        swatch,
                        Rect::from_min_max(pos2(u, 0.), pos2(u + 0.5, 1.)),
                        Color32::WHITE,
                    );
                }
                p.text(
                    r.left_center() + vec2(43., 0.),
                    Align2::LEFT_CENTER,
                    plane.title(),
                    title(14.),
                    if shown { TEXT } else { DIM },
                );
                p.text(
                    pos2(eye.left() - 5., r.center().y),
                    Align2::RIGHT_CENTER,
                    (plane.index() + 1).to_string(),
                    mono(12.),
                    DIM,
                );
                glyph(
                    p,
                    eye.center(),
                    if shown { Icon::Eye } else { Icon::EyeOff },
                    if toggle.hovered() {
                        GOLD
                    } else if shown {
                        MUTED
                    } else {
                        DIM
                    },
                );
                sel.on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(format!(
                        "Слой {}. Клавиша {}",
                        plane.title(),
                        plane.index() + 1
                    ));
                toggle
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(if shown {
                        "Скрыть слой"
                    } else {
                        "Показать слой"
                    });
            }
            ui.add_space(if compact { 1. } else { 9. });
            divider(ui);
            ui.add_space(if compact { 1. } else { 7. });
            ui.horizontal(|ui| {
                caption(ui, "НАБОР ПЛИТОК");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, Icon::Folder, "Заменить набор на свой PNG 64 × 32", true)
                        .clicked()
                    {
                        action = Some(AtlasAction::Open);
                    }
                });
            });
            let (r, res) = ui.allocate_exact_size(
                vec2(ui.available_width(), if compact { 44. } else { 64. }),
                Sense::click(),
            );
            let p = ui.painter();
            p.rect_filled(r, 5, INPUT);
            p.image(
                texture,
                Rect::from_center_size(
                    r.center(),
                    if compact {
                        vec2(64., 32.)
                    } else {
                        vec2(96., 48.)
                    },
                ),
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color32::WHITE,
            );
            if res.hovered() {
                p.rect_stroke(r, 5, Stroke::new(1., GOLD), StrokeKind::Inside);
            }
            describe(ui, &res, "Выбрать набор плиток PNG", None);
            if res.clicked() {
                action = Some(AtlasAction::Open)
            }
            res.on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text("Открыть свой PNG из двух плиток");
            ui.add_space(2.);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(short(ed.map().atlas().name(), 17))
                        .font(mono(12.))
                        .color(MUTED),
                )
                .on_hover_text(ed.map().atlas().name());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new("32 px").font(mono(12.)).color(DIM));
                });
            });
            ui.add_space(3.);
            if ui
                .add_sized(
                    vec2(ui.available_width(), 28.),
                    Button::new(RichText::new("Собрать из двух плиток").font(body(13.))),
                )
                .on_hover_text("Собрать из двух PNG 32 × 32. Ctrl+Shift+T")
                .clicked()
            {
                action = Some(AtlasAction::Compose);
            }
        });
    action
}
