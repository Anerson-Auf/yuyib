//! The native input owns text layout, selection, editing history and caret.
use super::{
    Result, modal,
    model::{Action, Board, Field},
};
use std::path::PathBuf;
use yuyib::{
    app::{NativeTextInput, NativeUiTextConfig, TextInputResponse},
    gameplay::dialogue::json::{MAX_CHOICE_TEXT_BYTES, MAX_NODE_TEXT_BYTES, MAX_SPEAKER_BYTES},
    platform::winit::event::WindowEvent,
    ui::{Rect, Size},
    ui_text::{FontSet, FontSource, TextEditLimits, TextEditor, TextLimits},
};

pub(super) fn font() -> Result<FontSource> {
    if let Some(path) = std::env::var_os("YUYIB_DEMO_FONT") {
        return Ok(FontSource::file(path));
    }
    if let Some(dir) = std::env::var_os("WINDIR") {
        let fonts = PathBuf::from(dir).join("Fonts");
        return Ok(FontSource::Set(FontSet::new(
            [
                FontSource::file(fonts.join("segoeui.ttf")),
                FontSource::file(fonts.join("seguisym.ttf")),
            ],
            TextLimits::default().max_font_bytes,
        )?));
    }
    for path in [
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/dejavu/DejaVuSans.ttf",
        "/System/Library/Fonts/Supplemental/Arial.ttf",
    ] {
        if std::path::Path::new(path).is_file() {
            return Ok(FontSource::file(path));
        }
    }
    Err("Укажите в YUYIB_DEMO_FONT путь к шрифту с кириллицей".into())
}

pub(super) struct Active {
    pub kind: Field,
    pub input: NativeTextInput,
    generation: u64,
}

impl Active {
    fn new(
        kind: Field,
        value: &str,
        area: Rect,
        scale: f32,
        clipboard: bool,
        generation: u64,
    ) -> Result<Self> {
        let limits = field_limits(kind, value);
        let mut editor = TextEditor::new(value, limits)?;
        editor.set_focused(true);
        editor.select_all()?;
        let config = NativeUiTextConfig::new(font()?).with_metrics(16. * scale, 23. * scale);
        let mut input = NativeTextInput::new(editor, config, area)?;
        #[cfg(all(windows, feature = "windows-clipboard"))]
        if clipboard {
            input.use_windows_clipboard();
        }
        #[cfg(not(all(windows, feature = "windows-clipboard")))]
        let _ = clipboard;
        input.set_focused(true);
        Ok(Self {
            kind,
            input,
            generation,
        })
    }
}

pub(super) fn field_limits(kind: Field, value: &str) -> TextEditLimits {
    let (max_bytes, max_lines) = match kind {
        Field::Search => (640, 1),
        Field::Caption(_) | Field::NewChoice => (MAX_CHOICE_TEXT_BYTES, 1),
        Field::Speaker => (MAX_SPEAKER_BYTES, 1),
        Field::Text | Field::NewNode(_) => {
            (MAX_NODE_TEXT_BYTES, 256.max(value.lines().count() + 1))
        }
        Field::Key | Field::Value => (value.len().max(96), 1),
    };
    TextEditLimits {
        max_bytes,
        max_lines,
        max_history: 32,
    }
}

fn initial(b: &Board, kind: Field) -> &str {
    let n = &b.file().nodes[b.selected];
    match kind {
        Field::Search => &b.query,
        Field::Text => &n.text,
        Field::Speaker => n.speaker.as_deref().unwrap_or(""),
        Field::Caption(i) => &n.choices[i].text,
        Field::NewNode(_) | Field::NewChoice => "",
        Field::Key | Field::Value => b
            .sheet
            .as_ref()
            .and_then(|s| s.draft.as_ref())
            .map_or("", |r| if kind == Field::Key { &r.key } else { &r.value }),
    }
}

pub(super) struct Session {
    pub b: Board,
    pub active: Option<Active>,
    pub clipboard: bool,
    pub visible: bool,
}

impl Session {
    pub(super) fn sync(&mut self, ui: &yuyib::app::ApplicationUi, size: Size) -> Result<()> {
        self.visible = false;
        let Some(kind) = self.b.field else {
            self.active = None;
            return Ok(());
        };
        if self.b.confirm.is_some() || super::panels::split(size).tiny {
            return Ok(());
        }
        let scale = ui.scale();
        let bounds = scale.physical_rect(modal::field(size, kind == Field::Search))?;
        if bounds.size.width < 32 || bounds.size.height < 30 {
            return Ok(());
        }
        let factor = scale.factor() as f32;
        if let Some(active) = &mut self.active
            && active.kind == kind
        {
            active
                .input
                .set_metrics_and_bounds(16. * factor, 23. * factor, bounds)?;
        } else {
            let value = initial(&self.b, kind);
            self.active = Some(Active::new(
                kind,
                value,
                bounds,
                factor,
                self.clipboard,
                self.b.revision,
            )?);
        }
        self.visible = true;
        Ok(())
    }

    pub(super) fn dispatch(&mut self, cmd: Action) {
        if self.b.exit {
            return;
        }
        if cmd == Action::Accept
            && self.b.confirm.is_none()
            && let Some(kind) = self.b.field
            && kind != Field::Search
        {
            if let Some(active) = &mut self.active
                && active.kind == kind
            {
                self.b.submit(active.input.editor().text().to_owned());
                if self.b.field.is_some() {
                    active.input.set_focused(true);
                }
            }
        } else {
            self.b.perform(cmd);
        }
        if self.b.field.is_none() {
            self.active = None;
            self.visible = false;
        }
    }

    pub(super) fn text_event(&mut self, event: &WindowEvent) -> bool {
        if self.b.confirm.is_some() || !self.visible {
            return false;
        }
        let Some(active) = &mut self.active else {
            return false;
        };
        let edit = &mut active.input;
        // Selection changes and caret motion should not hide a validation error.
        let invalid = self.b.warning.then(|| edit.editor().text().to_owned());
        let response = edit.handle_window_event(event);
        self.respond(response, invalid.as_deref())
    }

    fn respond(&mut self, response: TextInputResponse, invalid: Option<&str>) -> bool {
        let Some(active) = &mut self.active else {
            return false;
        };
        let edit = &mut active.input;
        match response {
            TextInputResponse::Ignored => return false,
            TextInputResponse::Submitted if active.kind == Field::Search => {
                edit.set_focused(true);
                self.b.perform(Action::Match(1));
            }
            TextInputResponse::Submitted => self.dispatch(Action::Accept),
            TextInputResponse::Cancelled => self.dispatch(Action::Cancel),
            TextInputResponse::Updated => {
                if self.b.warning && invalid.is_none_or(|text| text != edit.editor().text()) {
                    self.b.notify("", false);
                }
                if active.kind == Field::Search && edit.editor().text() != self.b.query {
                    self.b.update_search(edit.editor().text().to_owned());
                }
            }
            TextInputResponse::ClipboardRejected(_) => {
                self.b.notify("Буфер обмена недоступен", true)
            }
            TextInputResponse::Rejected(_) | TextInputResponse::LayoutRejected(_) => {
                self.b.notify("Сократите текст или число строк", true)
            }
            _ => {}
        }
        true
    }
}

impl yuyib::app::NativeTextOverlay for Session {
    fn active_input(&mut self) -> Option<(u64, &str, &mut NativeTextInput)> {
        if self.b.exit || !self.visible || self.b.confirm.is_some() {
            return None;
        }
        let active = self
            .active
            .as_mut()
            .filter(|a| self.b.field == Some(a.kind))?;
        Some((
            active.generation,
            modal::field_label(active.kind),
            &mut active.input,
        ))
    }

    fn on_text_response(&mut self, response: TextInputResponse) {
        self.respond(response, None);
    }
}
