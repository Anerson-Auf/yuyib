mod canvas;
mod links;
mod reach;

use self::canvas::Canvas;
use crate::{
    features::levels::{Session, Tool},
    shared::ui::*,
};
use eframe::egui::*;
use mapkit::{Result, world::MAX_LEVELS};

#[derive(Clone, Copy)]
pub enum Action {
    Add,
    Rename,
    Remove,
    Reload,
}

#[derive(Default)]
pub struct Workspace {
    canvas: Canvas,
    action: Option<Action>,
}

impl Workspace {
    pub fn fit(&mut self) {
        self.canvas.reset = true;
    }
    pub fn center(&mut self) {
        self.canvas.center = true;
    }

    pub fn status(&self, s: &Session) -> String {
        let coords = self
            .canvas
            .hovered
            .map_or_else(String::new, |[x, y]| format!("X {x}   Y {y}     "));
        let text = match (&s.start, s.tool) {
            (Some(at), Tool::Route) => format!(
                "Начало на этаже {}  {},{}. Укажите конец пути",
                short(&at.level, 20),
                at.cell[0],
                at.cell[1]
            ),
            (Some(at), _) => format!(
                "Из {}  {},{}. Выберите клетку на другом этаже",
                short(&at.level, 20),
                at.cell[0],
                at.cell[1]
            ),
            (_, Tool::Select) => "Выберите переход на плане. PgUp и PgDn меняют этаж".into(),
            (_, Tool::Reach) => reach::status(s, self.canvas.hovered),
            (_, Tool::Route) => "Укажите начало маршрута на свободной клетке".into(),
            (_, Tool::Both) => "Выберите первую клетку двустороннего перехода".into(),
            (_, Tool::Forward) => {
                "Выберите клетку, из которой можно будет уйти на другой этаж".into()
            }
            (_, Tool::Erase) => "Щёлкните переход или точку маршрута, чтобы убрать её".into(),
        };
        format!("{coords}{text}")
    }

    fn tools(&mut self, ui: &mut Ui, s: &mut Session) {
        let wide = ui.available_width() >= 802.;
        let room = ui.available_width() >= 588.;
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            let modes = [
                (
                    Tool::Select,
                    Icon::Select,
                    "Выбор",
                    "Выбрать переход   V",
                    83.,
                ),
                (
                    Tool::Both,
                    Icon::Link,
                    "Связать",
                    "Переход в обе стороны   B",
                    96.,
                ),
                (
                    Tool::Forward,
                    Icon::Forward,
                    "В одну сторону",
                    "Односторонний переход   D",
                    142.,
                ),
                (
                    Tool::Route,
                    Icon::Route,
                    "Маршрут",
                    "Задать маршрут   P",
                    104.,
                ),
                (
                    Tool::Reach,
                    Icon::Target,
                    "К цели",
                    "К цели   R\nShift и щелчок закрывают или открывают клетку\nShift и стрелки двигают рамку. Enter выбирает цель, Shift+Enter меняет проход",
                    91.,
                ),
                (
                    Tool::Erase,
                    Icon::Erase,
                    "Ластик",
                    "Убрать переход или маршрут   E",
                    91.,
                ),
            ];
            for (tool, icon, name, help, width) in modes {
                let show = wide
                    || matches!(tool, Tool::Both | Tool::Route)
                    || (room && tool == Tool::Reach);
                let enabled =
                    s.world().levels.len() > 1 || !matches!(tool, Tool::Both | Tool::Forward);
                let r = button(
                    ui,
                    icon,
                    if show { name } else { "" },
                    if show { width } else { 34. },
                    s.tool == tool,
                    enabled,
                );
                if !show {
                    describe(ui, &r, help, Some(s.tool == tool));
                }
                if r.on_hover_text(help).clicked() {
                    s.change_tool(tool);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(ui, Icon::Fit, "Вписать этаж   F", true).clicked() {
                    self.fit();
                }
                if icon_button(ui, Icon::Plus, "Приблизить", true).clicked() {
                    self.canvas.factor = 1.35;
                }
                let scale = (self.canvas.scale.max(1.) * 100.).round();
                ui.label(
                    RichText::new(format!("{scale:.0}%"))
                        .font(mono(12.))
                        .color(TEXT),
                );
                if icon_button(ui, Icon::Minus, "Отдалить", true).clicked() {
                    self.canvas.factor = 1. / 1.35;
                }
            });
        });
    }

    fn floors(&mut self, ui: &mut Ui, s: &mut Session) -> Result<()> {
        let count = s.world().levels.len();
        ui.horizontal(|ui| {
            caption(ui, "ЭТАЖИ");
            ui.label(
                RichText::new(format!("{count} / {MAX_LEVELS}"))
                    .font(mono(12.))
                    .color(DIM),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(
                    ui,
                    Icon::Plus,
                    if s.doc.is_bundle() {
                        "Для добавления карт распакуйте ZIP и откройте world.yworld"
                    } else {
                        "Добавить TMX или YPACK из той же папки"
                    },
                    count < MAX_LEVELS && !s.doc.is_bundle(),
                )
                .clicked()
                {
                    self.action = Some(Action::Add);
                }
            });
        });
        let height = (ui.available_height() - 192.).max(96.);
        let mut scroll = ScrollArea::vertical()
            .id_salt("world.floors")
            .max_height(height)
            .auto_shrink([false, false]);
        let mark = ui.scope_id().with("world.active");
        let previous = ui.ctx().data_mut(|d| d.get_temp::<usize>(mark));
        if previous != Some(s.floor) {
            let stride = 68. + ui.spacing().item_spacing.y;
            scroll = scroll
                .vertical_scroll_offset(((s.floor as f32 + 0.5) * stride - height * 0.5).max(0.));
            ui.ctx().data_mut(|d| d.insert_temp(mark, s.floor));
        }
        scroll.show(ui, |ui| {
            for i in 0..count {
                let level = &s.world().levels[i];
                let active = i == s.floor;
                let [w, h] = s.doc.sheet(i).unwrap().grid();
                let row = ui
                    .push_id(&level.id, |ui| {
                        let (r, row) =
                            ui.allocate_exact_size(vec2(ui.available_width(), 68.), Sense::click());
                        let p = ui.painter();
                        if active || row.hovered() {
                            p.rect_filled(r, 4, if active { SOFT } else { HOVER });
                        }
                        if active {
                            p.rect_filled(
                                Rect::from_min_size(r.min + vec2(0., 6.), vec2(3., 56.)),
                                2,
                                GOLD,
                            );
                        }
                        let box_rect =
                            Rect::from_center_size(r.left_center() + vec2(42., 0.), vec2(62., 44.));
                        self.canvas.thumbnail(ui, i, box_rect);
                        let text = box_rect.right_center() + vec2(10., 0.);
                        let q = p.with_clip_rect(p.clip_rect().intersect(r.shrink(4.)));
                        q.text(
                            text - vec2(0., 11.),
                            Align2::LEFT_CENTER,
                            short(&level.id, 16),
                            title(14.),
                            if active { GOLD } else { TEXT },
                        );
                        q.text(
                            text + vec2(0., 11.),
                            Align2::LEFT_CENTER,
                            format!("{w} × {h}"),
                            mono(12.),
                            MUTED,
                        );
                        describe(ui, &row, &format!("Этаж {}", level.id), Some(active));
                        row.on_hover_text(format!("{}\n{}", level.id, level.map))
                            .on_hover_cursor(CursorIcon::PointingHand)
                    })
                    .inner;
                if row.clicked() {
                    s.switch(i);
                }
            }
        });
        divider(ui);
        caption(ui, "ФАЙЛ ЭТАЖА");
        let source = &s.world().levels[s.floor].map;
        ui.add(Label::new(RichText::new(source).font(body(14.)).color(TEXT)).truncate())
            .on_hover_text(source);
        ui.horizontal(|ui| {
            if icon_button(ui, Icon::Up, "Выше", s.floor > 0).clicked() {
                s.reorder(s.floor - 1)?;
            }
            if icon_button(ui, Icon::Down, "Ниже", s.floor + 1 < count).clicked() {
                s.reorder(s.floor + 1)?;
            }
            if icon_button(ui, Icon::Brush, "Переименовать   F2", true).clicked() {
                self.action = Some(Action::Rename);
            }
            if icon_button(ui, Icon::Trash, "Убрать этаж из проекта", count > 1).clicked()
            {
                self.action = Some(Action::Remove);
            }
            Ok::<_, String>(())
        })
        .inner?;
        divider(ui);
        if s.doc.is_bundle() {
            ui.label(
                RichText::new("Сохранение в новый ZIP")
                    .font(mono(12.))
                    .color(DIM),
            )
            .on_hover_text("Чтобы добавить карту, распакуйте архив и откройте world.yworld");
            return Ok(());
        }
        if button(
            ui,
            Icon::Refresh,
            "Обновить карты",
            ui.available_width(),
            false,
            true,
        )
        .on_hover_text("Заново прочитать файлы этажей   Ctrl+R")
        .clicked()
        {
            self.action = Some(Action::Reload);
        }
        Ok(())
    }

    pub fn show(&mut self, ui: &mut Ui, s: &mut Session) -> Result<Option<Action>> {
        self.canvas.sync(ui.ctx(), s);
        let narrow = ui.available_width() < 1190.;
        let left = if narrow { 202. } else { 232. };
        let right = if narrow { 236. } else { 266. };
        Panel::left("levels.floors")
            .exact_size(left)
            .resizable(false)
            .frame(framed(PANEL, 12, 10))
            .show(ui, |ui| self.floors(ui, s))
            .inner?;
        Panel::right("levels.links")
            .exact_size(right)
            .resizable(false)
            .frame(Frame::new().fill(PANEL))
            .show(ui, |ui| {
                let h = (ui.available_height() * 0.32).clamp(171., 232.);
                let h = if s.coverage.is_some() { h + 36. } else { h };
                Panel::bottom("levels.trip")
                    .exact_size(h)
                    .resizable(false)
                    .frame(framed(PANEL, 13, 9))
                    .show(ui, |ui| links::trip(ui, s, &mut self.canvas))
                    .inner?;
                CentralPanel::default()
                    .frame(framed(PANEL, 13, 10))
                    .show(ui, |ui| links::links(ui, s, &mut self.canvas))
                    .inner
            })
            .inner?;
        Panel::top("levels.tools")
            .exact_size(46.)
            .resizable(false)
            .frame(framed(BAR, 8, 0))
            .show(ui, |ui| self.tools(ui, s));
        CentralPanel::default()
            .frame(Frame::NONE)
            .show(ui, |ui| self.canvas.draw(ui, s))
            .inner?;
        Ok(self.action.take())
    }

    #[cfg(test)]
    pub fn bounds(&self) -> Rect {
        self.canvas.map_rect.unwrap()
    }
}
