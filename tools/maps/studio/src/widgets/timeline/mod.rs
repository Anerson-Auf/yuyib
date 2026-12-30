use crate::{
    features::{
        projects::Project,
        sprites::{self, Clip, Frame as CellFrame, Region, Sprites},
    },
    shared::ui::*,
};
use eframe::egui::*;
use mapkit::Result;
use std::time::Duration;
use yuyib_2d::{PlaybackMode, SpriteAnimation, SpriteAnimationState, Texture};
use yuyib_assets::Assets;

mod strip;

struct Player {
    _assets: Assets<Texture>,
    anim: SpriteAnimation,
    state: SpriteAnimationState,
    last: f64,
    running: bool,
}

pub struct Timeline {
    pub doc: Project<Sprites>,
    clip: usize,
    frame: usize,
    region: usize,
    cell: [u32; 2],
    player: Option<Player>,
    texture: TextureHandle,
    pub cut: bool,
    follow: bool,
    pick_region: bool,
    name_id: Id,
    name: String,
}

impl Timeline {
    pub fn from(ctx: &Context, doc: Project<Sprites>) -> Self {
        let sheet = &doc.value.sheet;
        let texture = ctx.load_texture(
            "sprite-sheet",
            ColorImage::from_rgba_unmultiplied(
                [sheet.width as usize, sheet.height as usize],
                &sheet.rgba,
            ),
            TextureOptions::NEAREST,
        );
        let mut this = Self {
            doc,
            clip: 0,
            frame: 0,
            region: 0,
            cell: [1, 1],
            player: None,
            texture,
            cut: false,
            follow: true,
            pick_region: false,
            name_id: Id::NULL,
            name: String::new(),
        };
        this.reconcile();
        this
    }
    pub fn reconcile(&mut self) {
        self.clip = self.clip.min(self.doc.value.clips.len() - 1);
        self.frame = self.frame.min(self.active().frames.len() - 1);
        self.region = self.active().frames[self.frame].region;
        let r = &self.doc.value.regions[self.region];
        self.cell = [r.width, r.height];
        self.name_id = super::new_field_scope();
        self.name = self.active().name.clone();
        self.player = None;
        self.follow = true;
        self.pick_region = true;
    }
    fn active(&self) -> &Clip {
        &self.doc.value.clips[self.clip]
    }
    pub fn check_name(&self) -> Result<()> {
        if self.name != self.active().name {
            return Err("Задайте уникальное имя клипа до 256 байт".into());
        }
        Ok(())
    }
    fn select_frame(&mut self, index: usize) {
        self.frame = index;
        self.region = self.active().frames[index].region;
        self.pick_region = true;
        self.player = None;
        self.follow = true;
    }
    pub fn stop(&mut self) {
        self.player = None;
    }

    pub fn slice(&mut self) -> Result<()> {
        let asset = Sprites::grid(self.doc.value.sheet.clone(), self.cell[0], self.cell[1])?;
        let old = std::mem::replace(&mut self.doc.value, asset);
        self.doc.record(old, None);
        self.clip = 0;
        self.frame = 0;
        self.reconcile();
        Ok(())
    }

    fn play(&mut self, now: f64) -> Result<()> {
        if let Some(player) = &mut self.player {
            player.running = !player.running;
            player.last = now;
            return Ok(());
        }
        let mut assets = Assets::new();
        let anim = self.doc.value.animation(self.clip, &mut assets)?;
        let mut state = anim.state();
        if self.frame + 1 == anim.frames().len() && anim.playback() == PlaybackMode::Once {
            self.frame = 0;
        }
        let offset: Duration = anim.frames()[..self.frame]
            .iter()
            .map(|f| f.duration())
            .sum();
        state.advance(&anim, offset);
        self.player = Some(Player {
            _assets: assets,
            anim,
            state,
            last: now,
            running: true,
        });
        Ok(())
    }
    fn tick(&mut self, ctx: &Context, now: f64) {
        if let Some(player) = self.player.as_mut().filter(|p| p.running) {
            let delta = Duration::try_from_secs_f64(now - player.last).unwrap_or_default();
            player.last = now;
            player.state.advance(&player.anim, delta);
            let visible = player.state.frame_index(&player.anim);
            if self.frame != visible {
                self.frame = visible;
                self.follow = true;
            }
            if player.state.is_finished() {
                self.player = None;
            } else {
                let remaining = player
                    .state
                    .frame(&player.anim)
                    .duration()
                    .saturating_sub(player.state.elapsed());
                ctx.request_repaint_after(remaining.max(Duration::from_millis(8)));
            }
        }
    }

    fn insert_frame(&mut self, cell: CellFrame) -> Result<()> {
        self.doc.value.insert(self.clip, self.frame + 1, cell)?;
        self.select_frame(self.frame + 1);
        Ok(())
    }

    fn remove_frame(&mut self) {
        if self.active().frames.len() > 1 {
            self.doc.value.clips[self.clip].frames.remove(self.frame);
            self.select_frame(self.frame.min(self.active().frames.len() - 1));
        }
    }
    fn move_frame(&mut self, to: usize) {
        self.doc.value.clips[self.clip].frames.swap(self.frame, to);
        self.select_frame(to);
    }

    fn region_image(&self, p: &Painter, rect: Rect, r: &Region) {
        let size = &self.doc.value.sheet;
        let uv = Rect::from_min_max(
            pos2(
                r.x as f32 / size.width as f32,
                r.y as f32 / size.height as f32,
            ),
            pos2(
                (r.x + r.width) as f32 / size.width as f32,
                (r.y + r.height) as f32 / size.height as f32,
            ),
        );
        let scale = (rect.width() / r.width as f32).min(rect.height() / r.height as f32);
        let zoom = if scale >= 1. { scale.floor() } else { scale };
        let dst =
            Rect::from_center_size(rect.center(), vec2(r.width as f32, r.height as f32) * zoom);
        p.image(self.texture.id(), dst, uv, Color32::WHITE);
    }

    fn bank(&mut self, ui: &mut Ui) -> Result<()> {
        caption(ui, "АТЛАС");
        ui.add_space(4.);
        let sheet = &self.doc.value.sheet;
        ui.label(
            RichText::new(short(&sheet.name, 22))
                .font(title(15.))
                .color(TEXT),
        )
        .on_hover_text(&sheet.name);
        small(ui, &format!("{} × {} px", sheet.width, sheet.height));
        divider(ui);
        small(ui, "Размер кадра");
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 6.) * 0.5;
            for (ix, label, max) in [(0, "Ш  ", sheet.width), (1, "В  ", sheet.height)] {
                ui.add_sized(
                    vec2(w, 27.),
                    DragValue::new(&mut self.cell[ix])
                        .range(1..=max)
                        .prefix(label),
                );
            }
        });
        let (w, h) = (self.cell[0], self.cell[1]);
        let valid = sheet.width.is_multiple_of(w)
            && sheet.height.is_multiple_of(h)
            && sheet.width / w * (sheet.height / h) <= 4096;
        if ui
            .add_enabled(
                valid,
                Button::new("Разрезать по сетке").min_size(vec2(ui.available_width(), 30.)),
            )
            .on_disabled_hover_text("Нужны целые кадры, до 4096 областей")
            .clicked()
        {
            self.cut = true;
        }
        divider(ui);
        let n = self.doc.value.regions.len();
        caption(ui, &format!("ОБЛАСТИ   {n}"));
        let cols = 3;
        let cell = ((ui.available_width() - 20.) / cols as f32).floor();
        let mut list = ScrollArea::vertical()
            .id_salt("sprite.regions")
            .auto_shrink([false, false]);
        if std::mem::take(&mut self.pick_region) {
            let line = self.region / cols;
            list = list.vertical_scroll_offset(
                ((cell + ui.spacing().item_spacing.y) * line as f32 - ui.available_height() / 2.)
                    .max(0.),
            );
        }
        let mut insert = None;
        let regions = self.doc.value.regions.clone();
        list.show_rows(ui, cell, n.div_ceil(cols), |ui, range| {
            for row in range {
                ui.horizontal(|ui| {
                    for i in row * cols..((row + 1) * cols).min(n) {
                        let reg = &regions[i];
                        ui.push_id(i, |ui| {
                            let (area, r) =
                                ui.allocate_exact_size(Vec2::splat(cell), Sense::click());
                            let p = ui.painter();
                            p.rect_filled(area, 4, if r.hovered() { HOVER } else { INPUT });
                            self.region_image(p, area.shrink(4.), reg);
                            if self.region == i {
                                p.rect_stroke(area, 4, Stroke::new(1.5, GOLD), StrokeKind::Inside);
                            }
                            describe(ui, &r, &reg.name, Some(self.region == i));
                            if r.clicked() {
                                self.region = i
                            }
                            if r.double_clicked() {
                                insert = Some(i)
                            }
                            r.on_hover_text(format!(
                                "{}   {} × {}\nДвойной клик добавит кадр",
                                reg.name, reg.width, reg.height
                            ));
                        });
                    }
                });
            }
        });
        if let Some(region) = insert {
            self.insert_frame(CellFrame {
                region,
                ms: self.active().frames[self.frame].ms,
            })?;
        }
        Ok(())
    }

    fn properties(&mut self, ui: &mut Ui) -> Result<()> {
        let mut error = None;
        let n = self.doc.value.clips.len();
        ui.horizontal(|ui| {
            caption(ui, "КЛИПЫ");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(
                    ui,
                    Icon::Plus,
                    "Создать клип из выбранной области",
                    n < sprites::CLIP_LIMIT,
                )
                .clicked()
                {
                    let new = CellFrame {
                        region: self.region,
                        ms: self.active().frames[self.frame].ms,
                    };
                    match self.doc.value.add_clip(new) {
                        Ok(i) => {
                            self.clip = i;
                            self.frame = 0;
                            self.reconcile();
                        }
                        Err(e) => error = Some(e),
                    }
                }
                if icon_button(ui, Icon::Trash, "Удалить клип", n > 1).clicked() {
                    self.doc.value.clips.remove(self.clip);
                    self.frame = 0;
                    self.reconcile();
                }
            });
        });
        ScrollArea::vertical()
            .id_salt("sprite.clips")
            .max_height(90.)
            .show_rows(ui, 27., self.doc.value.clips.len(), |ui, rows| {
                for i in rows {
                    let clip = &self.doc.value.clips[i];
                    let text = format!("{}   /   {}", short(&clip.name, 15), clip.frames.len());
                    if ui
                        .push_id(&clip.name, |ui| {
                            ui.add_sized(
                                vec2(ui.available_width() - 10., 27.),
                                Button::selectable(self.clip == i, text),
                            )
                        })
                        .inner
                        .on_hover_text(&clip.name)
                        .clicked()
                    {
                        self.clip = i;
                        self.frame = 0;
                        self.reconcile()
                    }
                }
            });
        divider(ui);
        ScrollArea::vertical()
            .id_salt("sprite.props")
            .show(ui, |ui| {
                small(ui, "Имя клипа");
                let r = ui.add(
                    TextEdit::singleline(&mut self.name)
                        .id(self.name_id)
                        .font(mono(14.))
                        .desired_width(f32::INFINITY),
                );
                if r.changed() || r.lost_focus() {
                    let name = self.name.as_str();
                    if name.trim().is_empty()
                        || name.len() > 256
                        || name.chars().any(char::is_control)
                        || self
                            .doc
                            .value
                            .clips
                            .iter()
                            .enumerate()
                            .any(|(i, c)| i != self.clip && c.name == name)
                    {
                        if r.lost_focus() {
                            self.name = self.active().name.clone();
                            error = Some("Задайте уникальное имя клипа до 256 байт".into());
                        } else {
                            ui.colored_label(GOLD, "Нужно уникальное имя до 256 байт");
                        }
                    } else {
                        self.doc.value.clips[self.clip].name = name.into();
                    }
                }
                small(ui, "Воспроизведение");
                let seq = &mut self.doc.value.clips[self.clip];
                ui.horizontal(|ui| {
                    ui.spacing_mut().button_padding.x = 4.;
                    for (id, name) in [
                        (PlaybackMode::Loop, "Цикл"),
                        (PlaybackMode::Once, "Раз"),
                        (PlaybackMode::PingPong, "Туда-обратно"),
                    ] {
                        ui.selectable_value(&mut seq.playback, id, name);
                    }
                });
                divider(ui);
                let count = seq.frames.len();
                caption(ui, &format!("КАДР   {} / {}", self.frame + 1, count));
                ui.horizontal(|ui| {
                    let ms = &mut seq.frames[self.frame].ms;
                    ui.add_sized(
                        vec2(96., 29.),
                        DragValue::new(ms).range(1..=600000).suffix(" мс"),
                    );
                    if ui
                        .button("Для всех")
                        .on_hover_text("Установить эту длительность всем кадрам клипа")
                        .clicked()
                    {
                        let ms = *ms;
                        for cell in &mut seq.frames {
                            cell.ms = ms;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(self.frame > 0, Button::new("Раньше"))
                        .clicked()
                    {
                        self.move_frame(self.frame - 1)
                    }
                    if ui
                        .add_enabled(self.frame + 1 < count, Button::new("Позже"))
                        .clicked()
                    {
                        self.move_frame(self.frame + 1)
                    }
                    if icon_button(
                        ui,
                        Icon::Copy,
                        "Дублировать кадр",
                        count < sprites::FRAME_LIMIT,
                    )
                    .clicked()
                        && let Err(e) = self.insert_frame(self.active().frames[self.frame])
                    {
                        error = Some(e)
                    }
                    if icon_button(ui, Icon::Trash, "Удалить кадр", count > 1).clicked()
                    {
                        self.remove_frame()
                    }
                });
                divider(ui);
                small(ui, "Выбранная область");
                ui.label(
                    RichText::new(short(&self.doc.value.regions[self.region].name, 22))
                        .font(mono(13.))
                        .color(GOLD),
                );
                let cell = CellFrame {
                    region: self.region,
                    ms: self.active().frames[self.frame].ms,
                };
                if ui
                    .add_sized(
                        vec2(ui.available_width(), 30.),
                        Button::new("Заменить кадр"),
                    )
                    .clicked()
                {
                    self.doc.value.clips[self.clip].frames[self.frame] = cell;
                }
                if ui
                    .add_enabled(
                        count < sprites::FRAME_LIMIT,
                        Button::new("Добавить после кадра")
                            .min_size(vec2(ui.available_width(), 30.)),
                    )
                    .clicked()
                    && let Err(e) = self.insert_frame(cell)
                {
                    error = Some(e);
                }
            });
        error.map_or(Ok(()), Err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_playback_uses_the_entire_elapsed_interval() {
        let ctx = Context::default();
        let mut asset = sprites::sample();
        let clip = &mut asset.clips[0];
        clip.frames.truncate(2);
        for frame in &mut clip.frames {
            frame.ms = 120_000;
        }
        let mut desk = Timeline::from(&ctx, Project::new(asset));
        desk.play(0.).unwrap();
        desk.tick(&ctx, 120.);
        assert_eq!(desk.frame, 1);
    }
}
