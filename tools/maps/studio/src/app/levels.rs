mod commands;
mod dialog;
#[cfg(test)]
mod tests;

use super::{Studio, dialogs::primary, preview::Preview};
use crate::{
    features::levels::{Session, Tool},
    shared::ui::*,
    widgets::levels::{Action, Workspace},
};
use eframe::egui::*;
use mapkit::{Result, world::WorldDocument};
use rfd::FileDialog;
use std::path::{Path, PathBuf};

enum Intent {
    Open(PathBuf),
    Back,
    Quit,
    Remove,
    Rename(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Event {
    Preview,
    Back,
    Quit,
}

#[derive(Default)]
pub(super) struct Desk {
    session: Option<Session>,
    workspace: Workspace,
    pending: Option<Intent>,
    pub(super) error: Option<String>,
    notice: Option<(String, f64)>,
    event: Option<Event>,
    title: String,
    focus_name: bool,
    name_scope: u64,
}

fn sample() -> Option<PathBuf> {
    let path = Path::new("examples/levels.yworld");
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(path)))
        .into_iter()
        .chain([path.to_owned(), Path::new("..").join(path)])
        .find(|path| path.is_file())
}

impl Studio {
    pub(super) fn open_levels(&mut self, ctx: &Context, source: Option<PathBuf>) {
        self.ed.finish();
        let mut desk = Desk::default();
        let input = source.or_else(|| {
            if self.needs_save() {
                None
            } else if self.sample {
                sample()
            } else {
                self.ed.doc.path().map(Path::to_owned)
            }
        });
        if let Some(path) = input
            && let Err(why) = desk.load(&path)
        {
            desk.error = Some(why);
        }
        self.levels = Some(Box::new(desk));
        ctx.request_repaint();
    }

    pub(super) fn draw_levels(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let Some(desk) = self.levels.as_mut() else {
            return;
        };
        match desk.draw(ui) {
            Some(Event::Preview) => {
                if let Some(s) = &desk.session {
                    match Preview::world(&s.doc, s.id()) {
                        Ok(view) => {
                            self.preview = Some(view);
                            desk.notify(
                                &ctx,
                                "Открыт снимок проекта. Enter проходит через выбранный переход",
                            );
                            ctx.request_repaint_after(std::time::Duration::from_millis(300));
                        }
                        Err(why) => desk.error = Some(why),
                    }
                }
            }
            Some(action) => {
                self.levels = None;
                self.file_title.clear();
                if action == Event::Quit {
                    self.request(&ctx, super::Action::Quit);
                }
                ctx.request_repaint();
            }
            None => {}
        }
        self.sync_draft(&ctx);
    }
}

impl Desk {
    pub(super) fn dirty(&self) -> bool {
        self.session.as_ref().is_some_and(|s| s.doc.changed())
    }
    pub(super) fn request_close(&mut self) {
        if self.pending.is_none() && self.error.is_none() {
            self.request(Intent::Quit);
        }
    }

    fn name(&self) -> String {
        let Some(s) = &self.session else {
            return "Этажи".into();
        };
        let name = s
            .doc
            .path()
            .and_then(Path::file_name)
            .and_then(|x| x.to_str())
            .unwrap_or("Новые этажи");
        format!("{}{name}", if self.dirty() { "* " } else { "" })
    }

    fn notify(&mut self, ctx: &Context, text: &str) {
        self.notice = Some((text.to_owned(), ctx.input(|i| i.time) + 4.));
        ctx.request_repaint_after(std::time::Duration::from_secs(4));
    }

    fn header(&mut self, ui: &mut Ui) {
        let wide = ui.available_width() > 1110.;
        let loaded = self.session.is_some();
        let valid = self.session.as_ref().is_some_and(|s| s.doc.plan().is_ok());
        let undo = self.session.as_ref().is_some_and(Session::can_undo);
        let redo = self.session.as_ref().is_some_and(Session::can_redo);
        let ctx = ui.ctx().clone();
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing = vec2(4., 0.);
            if button(ui, Icon::Region, "Карта", 87., false, true)
                .on_hover_text("Вернуться к карте   Ctrl+Shift+L")
                .clicked()
            {
                self.request(Intent::Back);
            }
            bar_divider(ui);
            let name = self.name();
            ui.add(
                Label::new(
                    RichText::new(short(&name, if wide { 21 } else { 17 }))
                        .font(title(14.))
                        .color(TEXT),
                )
                .truncate(),
            )
            .on_hover_text(name);
            bar_divider(ui);
            if button(
                ui,
                Icon::Plus,
                if wide { "Из карты" } else { "" },
                if wide { 105. } else { 32. },
                false,
                true,
            )
            .on_hover_text("Начать проект с TMX или YPACK   Ctrl+N")
            .clicked()
            {
                self.choose(true);
            }
            if button(ui, Icon::Open, "Открыть", 103., false, true)
                .on_hover_text("Открыть проект этажей   Ctrl+O")
                .clicked()
            {
                self.choose(false);
            }
            if button(ui, Icon::Save, "Сохранить", 118., false, loaded)
                .on_hover_text("Сохранить проект этажей   Ctrl+S")
                .clicked()
            {
                self.save_current(&ctx, false);
            }
            if icon_button(
                ui,
                Icon::Copy,
                "Сохранить под новым именем   Ctrl+Shift+S",
                loaded,
            )
            .clicked()
            {
                self.save_current(&ctx, true);
            }
            bar_divider(ui);
            if icon_button(ui, Icon::Undo, "Отменить   Ctrl+Z", undo).clicked() {
                self.history(true);
            }
            if icon_button(ui, Icon::Redo, "Вернуть   Ctrl+Y", redo).clicked() {
                self.history(false);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(ui, Icon::Play, "2D / 3D", 109., true, valid)
                    .on_hover_text("Открыть проект в двух видах   F5")
                    .clicked()
                {
                    self.event = Some(Event::Preview);
                }
                if button(ui, Icon::Export, "ZIP", 75., false, valid)
                    .on_hover_text("Собрать переносимый проект   Ctrl+E")
                    .clicked()
                {
                    self.export(&ctx);
                }
            });
        });
    }

    fn empty(&mut self, ui: &mut Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.32).max(0.));
            ui.heading("Связать этажи");
            ui.add_space(8.);
            small(
                ui,
                "Для нового проекта выберите карту TMX или YPACK с диска.",
            );
            small(
                ui,
                "Сохраните все этажи в одной папке. Текущая карта останется открытой.",
            );
            ui.add_space(16.);
            if primary(ui, "  Создать из карты  ") {
                self.choose(true);
            }
            ui.add_space(6.);
            if ui.button("Открыть YWORLD или ZIP").clicked() {
                self.choose(false);
            }
            if let Some(path) = sample()
                && ui.button("Открыть пример с тоннелем").clicked()
            {
                self.request(Intent::Open(path));
            }
        });
    }

    fn draw(&mut self, ui: &mut Ui) -> Option<Event> {
        let ctx = ui.ctx().clone();
        let name = format!("{}  |  Этажи  |  Yuyib Maps", self.name());
        if name != self.title {
            self.title.clone_from(&name);
            ctx.send_viewport_cmd(ViewportCommand::Title(name));
        }
        if self.pending.is_none()
            && self.error.is_none()
            && let Err(why) = self.keys(&ctx)
        {
            self.error = Some(why);
        }
        if self.pending.is_some() || self.error.is_some() {
            ui.disable();
        }
        Panel::top("levels.header")
            .exact_size(57.)
            .resizable(false)
            .frame(framed(HEADER, 14, 0))
            .show(ui, |ui| self.header(ui));
        Panel::bottom("levels.info")
            .exact_size(31.)
            .resizable(false)
            .frame(framed(HEADER, 14, 0))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    if let Some((note, until)) = &self.notice
                        && ctx.input(|i| i.time) < *until
                    {
                        small(ui, note);
                    } else if let Some(s) = &self.session {
                        small(ui, &self.workspace.status(s));
                    } else {
                        small(ui, "Этажи");
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        small(ui, "Esc отменяет выбор");
                    });
                });
            });
        if let Some(s) = &mut self.session {
            match self.workspace.show(ui, s) {
                Ok(Some(action)) => self.act(&ctx, action),
                Err(why) => self.error = Some(why),
                Ok(None) => {}
            }
        } else {
            CentralPanel::default()
                .frame(framed(CANVAS, 16, 16))
                .show(ui, |ui| self.empty(ui));
        }
        self.dialog(&ctx);
        self.event.take()
    }
}
