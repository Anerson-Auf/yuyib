mod controls;
mod design;
mod dialogs;
mod levels;
mod preview;
mod recovery;
#[cfg(test)]
mod tests;
mod tiles;

use crate::{
    features::edits::{Editor, Plane, Tool},
    shared::ui::*,
    widgets::{
        canvas::{Sheet, View},
        inspector::Inspector,
        palette,
    },
};
use eframe::egui::*;
use mapkit::{Atlas, Document, Map, Output};
use rfd::FileDialog;
use std::path::{Path, PathBuf};

enum Action {
    New,
    Open(PathBuf),
    Recover(Box<Map>),
    Demo,
    Quit,
}
enum Popup {
    Create { w: u32, h: u32 },
    Confirm(Action),
    Export,
    Tiles(Box<tiles::Pair>),
    Drafts(Box<recovery::Browser>),
    Help,
    Error(String),
}
pub struct Studio {
    ed: Editor,
    view: View,
    inspector: Inspector,
    sheet: Sheet,
    popup: Option<Popup>,
    message: Option<(String, f64)>,
    sample: bool,
    closing: bool,
    file_title: String,
    drafts: recovery::Autosave,
    designer: Option<Box<design::Workbench>>,
    levels: Option<Box<levels::Desk>>,
    preview: Option<preview::Preview>,
}

impl Studio {
    pub fn new(ctx: &Context, source: Option<PathBuf>) -> Self {
        set_style(ctx);
        let mut popup = None;
        let mut sample = true;
        let doc = source
            .and_then(|path| match Document::open(&path) {
                Ok(doc) => {
                    sample = false;
                    Some(doc)
                }
                Err(e) => {
                    popup = Some(Popup::Error(e));
                    None
                }
            })
            .unwrap_or_else(|| Document::new(Map::demo()));
        let sheet = Sheet::from_atlas(ctx, doc.map.atlas());
        let mut result = Self {
            ed: Editor::new(doc),
            view: View::default(),
            inspector: Inspector::default(),
            sheet,
            popup,
            message: None,
            sample,
            closing: false,
            file_title: String::new(),
            drafts: recovery::Autosave::default(),
            designer: None,
            levels: None,
            preview: None,
        };
        if !result.ed.issues.is_empty() {
            result.inspector.report()
        }
        result
    }
    fn name(&self) -> String {
        let text = self
            .ed
            .doc
            .path()
            .and_then(Path::file_name)
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| {
                if self.sample {
                    "Пример.tmx".into()
                } else {
                    "Без имени.tmx".into()
                }
            });
        if self.needs_save() {
            format!("* {text}")
        } else {
            text
        }
    }
    fn change(&mut self, doc: Document, sample: bool) {
        self.drafts.finish();
        self.ed = Editor::new(doc);
        self.view = View::default();
        self.inspector = Inspector::default();
        if !self.ed.issues.is_empty() {
            self.inspector.report()
        }
        self.sample = sample;
        self.message = None
    }
    fn notify(&mut self, ctx: &Context, text: impl Into<String>) {
        self.message = Some((text.into(), ctx.input(|i| i.time) + 5.));
        ctx.request_repaint_after(std::time::Duration::from_secs(5));
    }
    fn error(&mut self, e: String) {
        self.popup = Some(Popup::Error(e));
        self.inspector.report();
    }
    fn request(&mut self, ctx: &Context, action: Action) {
        self.ed.finish();
        if self.needs_save() {
            self.popup = Some(Popup::Confirm(action))
        } else {
            self.perform(ctx, action)
        }
    }
    fn perform(&mut self, ctx: &Context, action: Action) {
        match action {
            Action::New => self.popup = Some(Popup::Create { w: 26, h: 18 }),
            Action::Demo => self.change(Document::new(Map::demo()), true),
            Action::Recover(map) => {
                self.change(Document::new(*map), false);
                self.drafts.restored = true;
                self.notify(ctx, "Открыта копия. Сохраните её под новым именем");
            }
            Action::Quit => {
                self.drafts.finish();
                self.closing = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            Action::Open(path) => match Document::open(&path) {
                Ok(doc) => self.change(doc, false),
                Err(e) => self.error(e),
            },
        }
    }
    fn choose(&mut self, ctx: &Context) {
        if let Some(path) = FileDialog::new()
            .set_title("Открыть карту или просмотреть этажи")
            .add_filter("Карты и этажи", &["tmx", "ypack", "yworld", "zip"])
            .add_filter("Карта Tiled", &["tmx"])
            .add_filter("Просмотр 2D и 3D", &["ypack", "yworld", "zip"])
            .pick_file()
        {
            self.open_file(ctx, path);
        }
    }

    fn preview_only(path: &Path) -> bool {
        path.extension().is_some_and(|ext| {
            ext.eq_ignore_ascii_case("yworld")
                || ext.eq_ignore_ascii_case("ypack")
                || ext.eq_ignore_ascii_case("zip")
        })
    }

    fn open_file(&mut self, ctx: &Context, path: PathBuf) {
        if Self::preview_only(&path) {
            self.open_preview(ctx, &path);
        } else {
            self.request(ctx, Action::Open(path));
        }
    }
    fn load_atlas(&mut self) {
        if let Some(path) = FileDialog::new()
            .set_title("Набор из двух плиток 32 × 32")
            .add_filter("Атлас", &["png"])
            .pick_file()
        {
            match Atlas::open(&path) {
                Ok(atlas) => self.ed.atlas(atlas),
                Err(e) => self.error(e),
            }
        }
    }
    fn valid(&mut self) -> bool {
        self.ed.finish();
        if let Err(e) = self.ed.map().ensure_valid() {
            self.error(e);
            return false;
        }
        true
    }
    fn save(&mut self, ctx: &Context, copy: bool) -> bool {
        if !self.valid() {
            return false;
        }
        let result = if copy || self.ed.doc.path().is_none() {
            let name = if self.sample {
                "survey.tmx"
            } else if copy {
                "copy.tmx"
            } else {
                "map.tmx"
            };
            let Some(path) = FileDialog::new()
                .set_title("Сохранить карту под новым именем")
                .add_filter("Карта Tiled", &["tmx"])
                .set_file_name(name)
                .save_file()
            else {
                return false;
            };
            self.ed.doc.save_as(&path)
        } else {
            self.ed.doc.save()
        };
        match result {
            Ok(()) => {
                self.sample = false;
                self.drafts.finish();
                self.notify(ctx, "Карта сохранена");
                true
            }
            Err(e) => {
                self.error(e);
                false
            }
        }
    }
    fn export(&mut self, ctx: &Context, kind: Output) {
        if !self.valid() {
            return;
        }
        let ext = kind.extension();
        let name = format!(
            "{}.{}",
            if kind == Output::Png {
                "preview"
            } else {
                "map"
            },
            ext
        );
        if let Some(path) = FileDialog::new()
            .set_title("Выгрузить в новый файл")
            .add_filter(ext.to_ascii_uppercase(), &[ext])
            .set_file_name(name)
            .save_file()
        {
            match self.ed.map().export(kind, &path) {
                Ok(()) => self.notify(
                    ctx,
                    format!(
                        "Экспорт завершён. {}",
                        path.file_name().unwrap_or_default().to_string_lossy()
                    ),
                ),
                Err(e) => self.error(e),
            }
        }
    }
    fn guard_close(&mut self, ctx: &Context) {
        if self.closing || !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        if !self.needs_save()
            && !self.designer.as_ref().is_some_and(|desk| desk.has_edits())
            && !self.levels.as_ref().is_some_and(|desk| desk.dirty())
        {
            return;
        }
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        if ctx.input(|i| i.viewport().minimized == Some(true)) {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        }
        if let Some(desk) = &mut self.levels {
            desk.request_close();
        } else if let Some(designer) = &mut self.designer {
            designer.request_close(ctx);
        } else {
            self.request(ctx, Action::Quit);
        }
        ctx.request_repaint();
    }

    fn draw(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.poll_preview(&ctx);
        if self.levels.is_some() {
            self.draw_levels(ui);
            return;
        }
        if let Some(designer) = self.designer.as_mut() {
            let exit = designer.draw(ui);
            self.sync_draft(&ctx);
            if let Some(exit) = exit {
                self.designer = None;
                self.file_title.clear();
                if exit == design::Exit::Quit {
                    self.request(&ctx, Action::Quit);
                }
                ctx.request_repaint();
            }
            return;
        }
        if ctx.text_edit_focused() {
            Self::text_clipboard(&ctx);
        }
        if self.popup.is_none() && !self.inspector.picking() {
            if !ctx.text_edit_focused()
                && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::L))
            {
                self.open_levels(&ctx, None);
                return;
            }
            if !ctx.text_edit_focused()
                && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::D))
            {
                self.open_design(&ctx, None);
                return;
            }
            self.shortcuts(&ctx)
        }
        if self.file_title != self.name() {
            self.file_title = self.name();
            ctx.send_viewport_cmd(ViewportCommand::Title(format!(
                "{}  |  Yuyib Maps",
                self.file_title
            )));
        }
        self.sheet.sync(&ctx, self.ed.map().atlas());
        let active = self.popup.is_none() && !self.inspector.picking();
        let w = ui.available_width();
        let narrow = w < 1160.;
        let small_height = ui.available_height() < 750.;
        Panel::top("files")
            .exact_size(57.)
            .resizable(false)
            .frame(framed(HEADER, 15, 0))
            .show(ui, |ui| {
                if !active {
                    ui.disable();
                }
                self.header(ui, narrow)
            });
        Panel::bottom("status")
            .exact_size(31.)
            .resizable(false)
            .frame(framed(HEADER, 14, 0))
            .show(ui, |ui| self.status(ui));
        Panel::left("tools")
            .exact_size(if narrow { 196. } else { 213. })
            .resizable(false)
            .frame(framed(PANEL, 12, 15))
            .show(ui, |ui| {
                if !active {
                    ui.disable();
                }
                match palette::show(ui, &mut self.ed, self.sheet.id()) {
                    Some(palette::AtlasAction::Open) => self.load_atlas(),
                    Some(palette::AtlasAction::Compose) => self.compose_tiles(),
                    None => {}
                }
            });
        Panel::right("detail")
            .exact_size(if narrow { 237. } else { 266. })
            .resizable(false)
            .frame(framed(PANEL, 15, 15))
            .show(ui, |ui| {
                if !active {
                    ui.disable();
                }
                match self.inspector.show(ui, &mut self.ed) {
                    Ok(Some(cell)) => self.view.focus(self.ed.map(), cell),
                    Ok(None) => {}
                    Err(e) => self.error(e),
                }
            });
        let nav_height = if small_height { 38. } else { 43. };
        self.view
            .prepare(ui.available_size() - vec2(0., nav_height), self.ed.map());
        Panel::top("view")
            .exact_size(nav_height)
            .resizable(false)
            .frame(framed(BAR, 10, 0))
            .show(ui, |ui| {
                if !active {
                    ui.disable();
                }
                self.navigation(ui);
            });
        CentralPanel::default().frame(Frame::NONE).show(ui, |ui| {
            if let Err(e) = self.view.show(
                ui,
                &mut self.ed,
                self.sheet.id(),
                active && !self.inspector.picking() && self.popup.is_none(),
            ) {
                self.error(e)
            }
        });
        if self.popup.is_none()
            && let Err(why) = self.inspector.reference_dialog(&ctx, &mut self.ed)
        {
            self.error(why);
        }
        self.dialog(&ctx);
        self.sync_draft(&ctx);
    }
}
impl eframe::App for Studio {
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        // A minimized window receives the close event without a UI pass.
        self.guard_close(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.draw(ui)
    }
}
