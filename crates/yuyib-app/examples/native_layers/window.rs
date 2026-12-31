use std::{
    cell::{Cell, RefCell},
    error::Error,
    ops::ControlFlow,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use yuyib_app::{
    Application, ApplicationUi, NativeTextGroup, NativeTextInput, NativeUiTextConfig,
    TextInputResponse, WindowsTextAccess,
};
use yuyib_platform::{WindowConfig, winit};
use yuyib_render::ClearColor;
use yuyib_ui_text::{FontSet, FontSource, TextEditLimits, TextEditor, TextError, TextLimits};

use super::{
    model::Layers,
    panel::{self, LIST, SIZE},
};

#[path = "../../../yuyib-ui-text/examples/windows_text_access/transport.rs"]
mod transport;

pub const BACKGROUND: ClearColor = ClearColor::linear(0.005, 0.008, 0.014, 1.0);
type Result<T> = std::result::Result<T, Box<dyn Error>>;

pub fn build(
    layers: Rc<RefCell<Layers>>,
    fallback: Option<&Path>,
) -> Result<(ApplicationUi, NativeTextInput)> {
    let dir = PathBuf::from(std::env::var_os("WINDIR").ok_or("WINDIR")?).join("Fonts");
    let face = FontSource::file(dir.join("segoeui.ttf"));
    let fonts = FontSet::new(
        [face.clone(), FontSource::file(dir.join("seguisym.ttf"))],
        TextLimits::default().max_font_bytes,
    )?;
    let ui = panel::ui(layers)?
        .with_text(NativeUiTextConfig::new(FontSource::Set(fonts)).with_metrics(15.0, 20.0))?;
    let mut editor = TextEditor::new(
        "",
        TextEditLimits {
            max_bytes: 256,
            max_lines: 1,
            max_history: 32,
        },
    )?;
    editor.set_focused(true);
    // Keep an optional, potentially large collection local to the editor.
    // The panel has a fixed vocabulary and its own smaller glyph atlas.
    let search_font = match fallback {
        Some(path) => FontSource::Set(FontSet::new(
            [face, FontSource::file(path)],
            TextLimits::default().max_font_bytes,
        )?),
        None => face,
    };
    let search = NativeTextInput::new(
        editor,
        NativeUiTextConfig::new(search_font).with_metrics(15.0, 20.0),
        panel::search(SIZE),
    )?;
    Ok((ui, search))
}

pub fn update(layers: &mut Layers, editor: &TextEditor, response: TextInputResponse) -> bool {
    let notice = match response {
        TextInputResponse::Rejected(_) => Some("Сократите запрос"),
        TextInputResponse::LayoutRejected(TextError::MissingGlyph { .. }) => {
            Some("Нет знака в шрифте")
        }
        TextInputResponse::LayoutRejected(_) => Some("Измените запрос"),
        TextInputResponse::ClipboardRejected(_) => Some("Буфер недоступен"),
        _ => None,
    };
    layers.edit(editor.text(), editor.display_text().is_empty(), notice)
}

pub fn run(probe: bool, fallback: Option<&Path>) -> Result<()> {
    let layers = Rc::new(RefCell::new(Layers::new()?));
    let (ui, search) = build(layers.clone(), fallback)?;
    let refresh = ui.component_refresh().ok_or("Missing component layer")?;
    let mut group = NativeTextGroup::new();
    #[cfg(feature = "windows-clipboard")]
    let search = {
        let mut search = search;
        if !probe {
            search.use_windows_clipboard();
        }
        search
    };
    group.insert("search", "Поиск слоёв", search)?;
    let mut access = WindowsTextAccess::new("Слои сцены").with_list_label(LIST, "Слои");
    let result = Rc::new(Cell::new(None));
    let errors = Rc::new(Cell::new(None));
    if probe {
        let outcome = result.clone();
        let failure = errors.clone();
        let mut client = None;
        access = access
            .on_rejected(move |error| failure.set(Some(error.to_string())))
            .with_hidden_window(move |window| {
                let step = (|| {
                    if client.is_none() {
                        let size = window.inner_size();
                        client = Some(transport::Client::launch(
                            include_str!("probe.ps1"),
                            window,
                            [size.width, size.height],
                            None,
                            false,
                        )?);
                    }
                    client.as_mut().expect("started").done()
                })();
                if matches!(step, Ok(false)) {
                    ControlFlow::Continue(Duration::from_millis(20))
                } else {
                    outcome.set(Some(step));
                    ControlFlow::Break(())
                }
            });
    }
    Application::new()
        .window(WindowConfig {
            title: "Слои сцены  ·  Yuyib".into(),
            width: SIZE.width,
            height: SIZE.height,
            ..Default::default()
        })
        .clear_color(BACKGROUND)
        .ui(ui)
        .run_with_accessible_text_group(
            group,
            access,
            |_, size, _| panel::search(size),
            |fields, key, response| {
                if let Some(field) = fields.get(key)
                    && update(&mut layers.borrow_mut(), field.editor(), response)
                {
                    refresh.request();
                }
            },
        )?;
    if probe {
        if let Some(message) = errors.take() {
            return Err(message.into());
        }
        result
            .take()
            .ok_or("UI Automation client did not finish")??;
        if layers.borrow().keys.len() != super::model::COUNT as usize {
            return Err("The full list was not restored".into());
        }
    }
    Ok(())
}
