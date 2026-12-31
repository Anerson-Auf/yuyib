use super::{Studio, dialogs::primary};
use crate::{
    features::{
        projects::Project,
        sprites::{self, Sprites},
    },
    shared::ui::*,
    widgets::{interface::Interface, timeline::Timeline},
};
use eframe::egui::*;
use mapkit::Result;
use rfd::FileDialog;
use std::path::{Path, PathBuf};
use yuyib_ui_layout::Layout as Document;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Exit {
    Maps,
    Quit,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Ui,
    Motion,
}
enum Intent {
    Open(PathBuf),
    Blank,
    Slice,
    Leave(Exit),
}
impl Page {
    fn suffix(self) -> &'static str {
        match self {
            Self::Ui => "yui",
            Self::Motion => "ysprite",
        }
    }
    fn for_path(path: &Path) -> Result<Self> {
        match path
            .extension()
            .and_then(|v| v.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "yui" => Ok(Self::Ui),
            "ysprite" | "png" => Ok(Self::Motion),
            _ => Err("Откройте макет YUI, клип YSPRITE или лист PNG".into()),
        }
    }
}

pub(super) struct Workbench {
    page: Page,
    layout: Interface,
    motion: Timeline,
    pending: Option<Intent>,
    error: Option<String>,
    notice: Option<(String, f64)>,
    title: String,
    exit: Option<Exit>,
}

impl Studio {
    pub(super) fn open_design(&mut self, ctx: &Context, source: Option<PathBuf>) {
        self.ed.finish();
        let mut desk = Workbench::new(ctx);
        if let Some(path) = source
            && let Err(why) = desk.perform(ctx, Intent::Open(path))
        {
            desk.error = Some(why);
        }
        self.designer = Some(Box::new(desk));
        ctx.request_repaint();
    }
}

impl Workbench {
    fn new(ctx: &Context) -> Self {
        Self {
            page: Page::Ui,
            layout: Interface::default(),
            motion: Timeline::from(ctx, Project::new(sprites::sample())),
            pending: None,
            error: None,
            notice: None,
            title: String::new(),
            exit: None,
        }
    }

    fn dirty(&self, page: Page) -> bool {
        match page {
            Page::Ui => self.layout.doc.dirty(),
            Page::Motion => self.motion.doc.dirty(),
        }
    }
    fn file(&self, page: Page) -> Option<&Path> {
        match page {
            Page::Ui => self.layout.doc.path(),
            Page::Motion => self.motion.doc.path(),
        }
    }
    fn name(&self, page: Page) -> String {
        let file = self
            .file(page)
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| match page {
                Page::Ui => "Панель.yui".into(),
                Page::Motion => "Ротор.ysprite".into(),
            });
        if self.dirty(page) {
            format!("* {file}")
        } else {
            file
        }
    }
    fn select(&mut self, page: Page) {
        self.motion.stop();
        self.page = page;
        self.notice = None;
    }

    fn perform(&mut self, ctx: &Context, intent: Intent) -> Result<()> {
        match intent {
            Intent::Leave(exit) => self.exit = Some(exit),
            Intent::Blank => {
                self.layout = Interface::from(Project::new(Document::blank()));
                self.select(Page::Ui);
            }
            Intent::Slice => self.motion.slice()?,
            Intent::Open(path) => {
                let page = Page::for_path(&path)?;
                match page {
                    Page::Ui => {
                        self.layout = Interface::from(Project::load(&path, Document::decode)?)
                    }
                    Page::Motion => {
                        let project = if path
                            .extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
                        {
                            Project::new(Sprites::load_png(&path)?)
                        } else {
                            Project::load(&path, |bytes| Sprites::decode(&path, bytes))?
                        };
                        self.motion = Timeline::from(ctx, project);
                    }
                }
                self.select(page);
            }
        }
        Ok(())
    }

    fn request(&mut self, ctx: &Context, intent: Intent) {
        self.motion.stop();
        let confirm = match &intent {
            Intent::Leave(_) => self.has_edits(),
            Intent::Blank => self.dirty(Page::Ui),
            Intent::Open(path) => match Page::for_path(path) {
                Ok(page) => self.dirty(page),
                Err(why) => {
                    self.error = Some(why);
                    return;
                }
            },
            Intent::Slice => true,
        };
        if confirm {
            self.pending = Some(intent)
        } else if let Err(why) = self.perform(ctx, intent) {
            self.error = Some(why);
        }
    }

    fn choose(&mut self, ctx: &Context, png: bool) {
        self.motion.stop();
        let chooser = FileDialog::new().set_title("Открыть в редакторе 2D");
        let dialog = if png {
            chooser.add_filter("Лист кадров", &["png"])
        } else {
            chooser.add_filter("Макет, анимация или лист", &["yui", "ysprite", "png"])
        };
        if let Some(path) = dialog.pick_file() {
            self.request(ctx, Intent::Open(path))
        }
    }
    fn save(&mut self, ctx: &Context, page: Page, copy: bool) -> Result<bool> {
        self.motion.stop();
        match page {
            Page::Ui => self.layout.check_name()?,
            Page::Motion => self.motion.check_name()?,
        }
        let path = if !copy && let Some(path) = self.file(page) {
            path.to_owned()
        } else {
            let ext = page.suffix();
            let base = match page {
                Page::Ui => "panel",
                Page::Motion => "sprites",
            };
            let name = if copy {
                format!("{base}_copy.{ext}")
            } else {
                format!("{base}.{ext}")
            };
            let Some(path) = FileDialog::new()
                .set_title("Сохранить в новый файл")
                .add_filter("Yuyib", &[ext])
                .set_file_name(name)
                .save_file()
            else {
                return Ok(false);
            };
            if copy && Some(path.as_path()) == self.file(page) {
                return Err("Для копии нужно другое имя".into());
            }
            if path.extension().is_none() {
                path.with_extension(ext)
            } else {
                path
            }
        };
        match page {
            Page::Ui => {
                let data = self.layout.doc.value.encode()?;
                self.layout.doc.save(&path, data, None)?;
            }
            Page::Motion => {
                let asset = &self.motion.doc.value;
                let data = asset.encode()?;
                let sheet = asset.sheet.clone();
                self.motion
                    .doc
                    .save(&path, data, Some((&sheet.name, &sheet.png)))?;
            }
        }
        self.notice = Some((
            format!("Сохранено   {}", path.display()),
            ctx.input(|i| i.time) + 5.,
        ));
        ctx.request_repaint_after(std::time::Duration::from_secs(5));
        Ok(true)
    }
    fn save_current(&mut self, ctx: &Context, copy: bool) {
        if let Err(e) = self.save(ctx, self.page, copy) {
            self.error = Some(e);
        }
    }
    fn history(&mut self, undo: bool) {
        match self.page {
            Page::Ui => {
                if undo {
                    self.layout.doc.undo()
                } else {
                    self.layout.doc.redo()
                }
                self.layout.reset_selection()
            }
            Page::Motion => {
                if undo {
                    self.motion.doc.undo()
                } else {
                    self.motion.doc.redo()
                }
                self.motion.reconcile()
            }
        }
    }

    fn header(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            if button(ui, Icon::Region, "Карты", 92., false, true).clicked() {
                self.request(&ctx, Intent::Leave(Exit::Maps));
            }
            bar_divider(ui);
            for (page, name) in [(Page::Ui, "Интерфейс"), (Page::Motion, "Анимация")]
            {
                let active = self.page == page;
                let name = if self.dirty(page) {
                    format!("{name} *")
                } else {
                    name.to_owned()
                };
                let label =
                    RichText::new(name)
                        .font(title(15.))
                        .color(if active { GOLD } else { MUTED });
                let resp = ui.add_sized(
                    vec2(122., 34.),
                    Button::new(label).selected(active).fill(if active {
                        TINT
                    } else {
                        Color32::TRANSPARENT
                    }),
                );
                if resp.clicked() {
                    self.select(page);
                }
            }
            bar_divider(ui);
            let (can_undo, can_redo) = match self.page {
                Page::Ui => (self.layout.doc.can_undo(), self.layout.doc.can_redo()),
                Page::Motion => (self.motion.doc.can_undo(), self.motion.doc.can_redo()),
            };
            if icon_button(ui, Icon::Undo, "Отменить   Ctrl+Z", can_undo).clicked() {
                self.history(true)
            }
            if icon_button(ui, Icon::Redo, "Вернуть   Ctrl+Y", can_redo).clicked() {
                self.history(false)
            }
            if ui.available_width() > 660. {
                let name = self.name(self.page);
                ui.label(RichText::new(short(&name, 20)).color(MUTED).font(mono(12.)))
                    .on_hover_text(name);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(ui, Icon::Save, "Сохранить", 125., true, true)
                    .on_hover_text("Ctrl+S")
                    .clicked()
                {
                    self.save_current(&ctx, false)
                }
                if icon_button(ui, Icon::Copy, "Сохранить как   Ctrl+Shift+S", true).clicked()
                {
                    self.save_current(&ctx, true)
                }
                if button(ui, Icon::Open, "Открыть", 106., false, true)
                    .on_hover_text("YUI, YSPRITE или PNG   Ctrl+O")
                    .clicked()
                {
                    self.choose(&ctx, false)
                }
                if self.page == Page::Ui {
                    if button(ui, Icon::Plus, "Макет", 90., false, true)
                        .on_hover_text("Новый макет")
                        .clicked()
                    {
                        self.request(&ctx, Intent::Blank)
                    }
                } else if button(ui, Icon::Plus, "Лист PNG", 112., false, true).clicked() {
                    self.choose(&ctx, true)
                }
            });
        });
    }

    fn dialog(&mut self, ctx: &Context) {
        let mut proceed = false;
        let mut cancel = false;
        let mut save = false;
        let mut affected = Vec::new();
        let modal = Modal::new(Id::unique("design.message")).frame(
            framed(PANEL, 22, 18)
                .corner_radius(10)
                .stroke(Stroke::new(1., HOVER)),
        );
        if let Some(error) = &self.error {
            let response = modal.show(ctx, |ui| {
                ui.set_width(390.);
                ui.heading("Проверьте данные");
                ui.add_space(6.);
                ui.label(error);
                ui.add_space(12.);
                if primary(ui, "Понятно") {
                    cancel = true
                }
            });
            if response.should_close() || cancel {
                self.error = None;
            }
        } else if let Some(intent) = &self.pending {
            let slice = matches!(intent, Intent::Slice);
            let response = modal.show(ctx, |ui| {
                ui.set_width(438.);
                if slice {
                    ui.heading("Разрезать лист заново?");
                    ui.label(
                        "Текущие клипы заменит последовательность ячеек. Действие можно отменить.",
                    );
                } else {
                    ui.heading("Сохранить изменения?");
                    for page in [Page::Ui, Page::Motion] {
                        let include = match intent {
                            Intent::Open(p) => Page::for_path(p) == Ok(page),
                            Intent::Blank => page == Page::Ui,
                            _ => true,
                        };
                        if include && self.dirty(page) {
                            ui.label(self.name(page));
                            affected.push(page);
                        }
                    }
                }
                ui.add_space(16.);
                ui.horizontal(|ui| {
                    if slice {
                        proceed = primary(ui, "Разрезать");
                    } else {
                        save = primary(ui, "Сохранить");
                        proceed = ui.button("Не сохранять").clicked();
                    }
                    cancel = ui.button("Отмена").clicked();
                });
            });
            if response.should_close() || cancel {
                self.pending = None;
                return;
            }
            if save {
                for page in affected {
                    match self.save(ctx, page, false) {
                        Ok(true) => {}
                        Ok(false) => {
                            self.pending = None;
                            return;
                        }
                        Err(e) => {
                            self.pending = None;
                            self.error = Some(e);
                            return;
                        }
                    }
                }
                proceed = true;
            }
            if proceed
                && let Some(action) = self.pending.take()
                && let Err(e) = self.perform(ctx, action)
            {
                self.error = Some(e);
            }
        }
    }

    pub(super) fn has_edits(&self) -> bool {
        self.dirty(Page::Ui) || self.dirty(Page::Motion)
    }

    pub(super) fn request_close(&mut self, ctx: &Context) {
        if self.pending.is_none() && self.error.is_none() {
            self.request(ctx, Intent::Leave(Exit::Quit));
        }
    }

    pub(super) fn draw(&mut self, ui: &mut Ui) -> Option<Exit> {
        let ctx = ui.ctx().clone();
        let title = format!("{}  |  Yuyib 2D", self.name(self.page));
        if self.title != title {
            self.title = title.clone();
            ctx.send_viewport_cmd(ViewportCommand::Title(title));
        }
        let mut save = None;
        if self.pending.is_none() && self.error.is_none() {
            if ctx.text_edit_focused() {
                Studio::text_clipboard(&ctx);
            }
            let key = |mods, k| ctx.input_mut(|i| i.consume_key(mods, k));
            let cmd = Modifiers::COMMAND;
            if key(cmd | Modifiers::SHIFT, Key::S) {
                save = Some(true)
            } else if key(cmd, Key::S) {
                save = Some(false)
            } else if key(cmd, Key::O) {
                self.choose(&ctx, false)
            } else if !ctx.text_edit_focused() {
                if key(cmd, Key::Y) || key(cmd | Modifiers::SHIFT, Key::Z) {
                    self.history(false)
                } else if key(cmd, Key::Z) {
                    self.history(true)
                }
            }
        }
        let enabled = self.pending.is_none() && self.error.is_none();
        if !enabled {
            ui.disable();
        }
        let preview_keys = if self.page == Page::Ui && ui.is_enabled() {
            self.layout.take_preview_keys(&ctx)
        } else {
            Vec::new()
        };
        Panel::top("design.files")
            .exact_size(57.)
            .resizable(false)
            .frame(framed(HEADER, 14, 0))
            .show(ui, |ui| self.header(ui));
        Panel::bottom("design.info")
            .exact_size(31.)
            .resizable(false)
            .frame(framed(HEADER, 14, 0))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    let notice = self.notice.as_ref().filter(|(_, end)| ctx.input(|i| i.time) < *end);
                    let text = match self.page {
                        Page::Ui if !self.layout.status.is_empty() => self.layout.status.as_str(),
                        Page::Ui => "Перетащите элемент или его угол. Shift отключает привязку. Ctrl+D создаёт копию.",
                        Page::Motion => "Пробел запускает анимацию. Стрелки переключают кадры. Двойной клик по области добавляет кадр.",
                    };
                    if let Some((msg, _)) = notice {
                        ui.label(RichText::new(short(msg, 110)).font(body(13.)).color(GREEN))
                            .on_hover_text(msg);
                    } else {
                        small(ui, text)
                    }
                });
            });
        let result = match self.page {
            Page::Ui => self.layout.show(ui, &preview_keys),
            Page::Motion => self.motion.show(ui),
        };
        if let Err(e) = result {
            self.error = Some(e);
        } else if let Some(copy) = save
            && self.pending.is_none()
            && self.error.is_none()
        {
            self.save_current(&ctx, copy);
        }
        if std::mem::take(&mut self.motion.cut) {
            self.request(&ctx, Intent::Slice);
        }
        self.dialog(&ctx);
        self.exit.take()
    }
}
