use super::*;

const STEP: f32 = 82.;

pub(super) fn visible(x: f32, width: f32, len: usize) -> std::ops::Range<usize> {
    let lo = ((x / STEP).floor() as usize).saturating_sub(1).min(len);
    let hi = (((x + width) / STEP).ceil() as usize)
        .saturating_add(1)
        .min(len);
    lo..hi
}
impl Timeline {
    fn frames(&mut self, ui: &mut Ui) {
        let n = self.active().frames.len();
        let mut scroll = ScrollArea::horizontal()
            .id_salt("sprite.frames")
            .auto_shrink([false, true]);
        if std::mem::take(&mut self.follow) {
            scroll = scroll.horizontal_scroll_offset(
                ((self.frame as f32 + 0.5) * STEP - ui.available_width() * 0.5).max(0.),
            );
        }
        let mut selected = None;
        scroll.show_viewport(ui, |ui, view| {
            let (all, _) = ui.allocate_exact_size(vec2(n as f32 * STEP, 88.), Sense::hover());
            for i in visible(view.left(), view.width(), n) {
                let cell = self.active().frames[i];
                let r =
                    Rect::from_min_size(all.min + vec2(i as f32 * STEP, 0.), vec2(STEP - 6., 87.));
                let resp = ui.interact(
                    r,
                    ui.scope_id().with(("frame", self.clip, i)),
                    Sense::click(),
                );
                let p = ui.painter();
                let active = i == self.frame;
                p.rect_filled(
                    r,
                    5,
                    if active {
                        TINT
                    } else if resp.hovered() {
                        HOVER
                    } else {
                        INPUT
                    },
                );
                let tint = if active { GOLD } else { MUTED };
                if active {
                    p.rect_stroke(r, 5, Stroke::new(1.5, GOLD), StrokeKind::Inside);
                }
                let top = r.min + vec2(0., 2.);
                self.region_image(
                    p,
                    Rect::from_min_size(top, vec2(r.width(), 63.)),
                    &self.doc.value.regions[cell.region],
                );
                p.text(
                    r.center_bottom() - vec2(0., 5.),
                    Align2::CENTER_BOTTOM,
                    format!("{} мс", cell.ms),
                    mono(12.),
                    tint,
                );
                describe(
                    ui,
                    &resp,
                    &format!("Кадр {}. {} мс", i + 1, cell.ms),
                    Some(active),
                );
                if resp.clicked() {
                    selected = Some(i)
                }
            }
        });
        if let Some(i) = selected {
            self.select_frame(i);
            self.follow = false;
        }
    }

    fn preview(&self, ui: &mut Ui) {
        let (space, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
        let index = self.active().frames[self.frame].region;
        let r = &self.doc.value.regions[index];
        let painter = ui.painter_at(space);
        let dims = vec2(r.width as f32, r.height as f32);
        let room = (space.size() - vec2(62., 82.)).max(vec2(1., 1.));
        let scale = (room.x / dims.x).min(room.y / dims.y).min(16.);
        let scale = if scale >= 1. { scale.floor() } else { scale };
        let area = Rect::from_center_size(space.center(), dims * scale);
        painter.rect_filled(area, 0, Color32::from_rgb(27, 34, 41));
        let check = (area.width().max(area.height()) / 32.).max(12.);
        let grid = painter.with_clip_rect(area);
        for y in 0..(area.height() / check).ceil() as usize {
            for x in (y % 2..(area.width() / check).ceil() as usize).step_by(2) {
                grid.rect_filled(
                    Rect::from_min_size(
                        area.min + vec2(x as f32, y as f32) * check,
                        Vec2::splat(check),
                    ),
                    0,
                    Color32::from_rgb(36, 43, 51),
                );
            }
        }
        self.region_image(&painter, area, r);
        painter.rect_stroke(
            area.expand(1.),
            0,
            Stroke::new(1., LINE),
            StrokeKind::Outside,
        );
        painter.text(
            pos2(space.center().x, area.bottom() + 13.),
            Align2::CENTER_TOP,
            format!(
                "{}   /   {} × {} px   /   {:.0}%",
                short(&r.name, 20),
                r.width,
                r.height,
                scale * 100.
            ),
            mono(12.),
            MUTED,
        );
    }

    pub fn show(&mut self, ui: &mut Ui) -> Result<()> {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        if !ctx.input(|i| i.focused) || !ui.is_enabled() {
            self.stop();
        }
        self.tick(&ctx, now);
        let old = self.doc.value.clone();
        let mut error = None;
        let mut play = false;
        if !ctx.text_edit_focused() && ui.is_enabled() {
            let key = |key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key));
            if key(Key::Space) {
                play = true
            }
            if key(Key::Delete) {
                self.remove_frame()
            }
            if key(Key::ArrowLeft) {
                self.select_frame(self.frame.saturating_sub(1));
            }
            if key(Key::ArrowRight) {
                self.select_frame((self.frame + 1).min(self.active().frames.len() - 1));
            }
        }
        let narrow = ui.available_width() < 1150.;
        Panel::left("sheet.bank")
            .exact_size(if narrow { 206. } else { 235. })
            .resizable(false)
            .frame(framed(PANEL, 12, 16))
            .show(ui, |ui| {
                if let Err(e) = self.bank(ui) {
                    error = Some(e);
                }
            });
        Panel::right("sheet.properties")
            .exact_size(if narrow { 254. } else { 282. })
            .resizable(false)
            .frame(framed(PANEL, 14, 16))
            .show(ui, |ui| {
                if let Err(e) = self.properties(ui) {
                    error = Some(e);
                }
            });
        Panel::top("sheet.bar")
            .exact_size(48.)
            .resizable(false)
            .frame(framed(BAR, 14, 0))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    if ui.button("В начало").clicked() {
                        self.select_frame(0);
                    }
                    let running = self.player.as_ref().is_some_and(|p| p.running);
                    if ui
                        .add_sized(
                            vec2(106., 31.),
                            Button::new(
                                RichText::new(if running { "Пауза" } else { "Пуск" })
                                    .color(CANVAS)
                                    .font(title(14.)),
                            )
                            .fill(GOLD),
                        )
                        .on_hover_text("Пробел")
                        .clicked()
                    {
                        play = true;
                    }
                    bar_divider(ui);
                    let mut ms = self
                        .active()
                        .frames
                        .iter()
                        .map(|f| u64::from(f.ms))
                        .sum::<u64>();
                    if self.active().playback == PlaybackMode::PingPong {
                        let n = self.active().frames.len();
                        ms += self
                            .active()
                            .frames
                            .iter()
                            .skip(1)
                            .take(n.saturating_sub(2))
                            .map(|f| u64::from(f.ms))
                            .sum::<u64>();
                    }
                    small(
                        ui,
                        &format!("{} кадров   /   {ms} мс", self.active().frames.len()),
                    );
                });
            });
        Panel::bottom("sheet.frames")
            .exact_size(141.)
            .resizable(false)
            .frame(framed(BAR, 14, 10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    caption(ui, "ПОСЛЕДОВАТЕЛЬНОСТЬ");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        small(
                            ui,
                            &format!("{} / {}", self.frame + 1, self.active().frames.len()),
                        );
                    });
                });
                self.frames(ui);
            });
        CentralPanel::default()
            .frame(framed(CANVAS, 0, 0))
            .show(ui, |ui| self.preview(ui));
        if old != self.doc.value
            && let Err(why) = self.doc.value.check_budget()
        {
            self.doc.value = old;
            self.reconcile();
            return Err(why);
        }
        if super::super::record_edit(&ctx, &mut self.doc, old) {
            self.stop();
        }
        if play {
            self.play(now)?;
            ctx.request_repaint();
        }
        error.map_or(Ok(()), Err)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_visible_cells_and_neighbours_are_created() {
        for n in [256, 1024, 32000] {
            assert!(super::visible(8200., 720., n).len() <= 12);
        }
        assert_eq!(super::visible(0., 600., 3), 0..3);
        assert!(super::visible(8200., 720., 1).is_empty());
    }
}
