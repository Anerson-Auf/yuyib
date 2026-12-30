//! Native controls on a hidden Application HWND. Add `--text` for a mixed
//! window or `--ime` for a synthetic preedit that must block all controls.

#[cfg(all(windows, feature = "windows-accessibility"))]
use yuyib_platform::winit;

#[cfg(all(windows, feature = "windows-accessibility"))]
#[path = "../../yuyib-ui-text/examples/windows_text_access/transport.rs"]
mod transport;

#[cfg(not(all(windows, feature = "windows-accessibility")))]
fn main() -> Result<(), &'static str> {
    Err("native_ui_access requires Windows and --features windows-accessibility")
}

#[cfg(all(windows, feature = "windows-accessibility"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::{
        cell::Cell,
        num::NonZeroU32,
        ops::ControlFlow,
        path::PathBuf,
        rc::Rc,
        time::{Duration, Instant},
    };
    use winit::dpi::PhysicalSize;
    use yuyib_app::{
        Application, ApplicationUi, NativeTextInput, NativeUiTextConfig, WindowsTextAccess,
    };
    use yuyib_input::{UiDpiPolicy, WinitUiAdapter};
    use yuyib_platform::WindowConfig;
    use yuyib_ui::{
        Color, ColorToken, Dimension, Insets, LayoutConstraints, Point, Rect, Size, UiError,
        UiInputState, UiTree, WidgetId, WidgetStyle,
        components::{ActionMap, UniformList, button, checkbox, column, toggle},
    };
    use yuyib_ui_text::{FontSource, TextEditor};

    #[derive(Clone, Copy, Default, PartialEq, Eq)]
    struct Model {
        applied: bool,
        grid: bool,
        snap: bool,
    }

    #[derive(Clone, Copy)]
    enum Command {
        Apply,
        Grid(bool),
        Snap(bool),
        Unexpected,
    }

    const COUNT: usize = 100_000;
    const ROW: u32 = 40;

    fn view(
        model: Model,
        state: &mut UiInputState,
    ) -> Result<(UiTree, ActionMap<Command>), UiError> {
        let row = LayoutConstraints::auto()
            .with_width(Dimension::Fill)
            .with_height(Dimension::Points(ROW));
        let style = |enabled| {
            WidgetStyle::default()
                .with_padding(Insets::all(8))
                .with_foreground(ColorToken::Text)
                .with_background(if enabled {
                    ColorToken::Custom(Color::rgb(25, 82, 142))
                } else {
                    ColorToken::SurfaceMuted
                })
        };
        let list = UniformList::new(WidgetId::new(5), COUNT, NonZeroU32::new(24).unwrap(), 72)?;
        if model.applied {
            list.reveal(state, COUNT - 1);
        }
        let label = if model.applied {
            "Готово"
        } else {
            "Применить"
        };
        column(WidgetId::new(0))
            .child(
                button(WidgetId::new(1), label, Command::Apply)
                    .with_style(style(true))
                    .with_constraints(row),
            )
            .child(
                checkbox(WidgetId::new(2), "Сетка", model.grid, Command::Grid)
                    .with_style(style(model.grid))
                    .with_constraints(row),
            )
            .child(
                toggle(WidgetId::new(3), "Привязка", model.snap, Command::Snap)
                    .with_style(style(model.snap))
                    .with_constraints(row),
            )
            .child(
                button(WidgetId::new(4), "Печать", Command::Unexpected)
                    .with_style(style(false).with_background(ColorToken::Surface))
                    .with_enabled(false)
                    .with_constraints(row),
            )
            .child(list.rows(state, |index| {
                button(
                    list.row_id(&index.to_string()),
                    format!("Слой {index}"),
                    Command::Unexpected,
                )
                .with_style(style(false).with_padding(Insets::all(2)))
            }))
            .build()
    }

    let started = Instant::now();
    let (mixed, preview) = match std::env::args_os().nth(1) {
        None => (false, false),
        Some(arg) if arg == "--text" => (true, false),
        Some(arg) if arg == "--ime" => (true, true),
        _ => return Err("expected --text, --ime or no arguments".into()),
    };
    let path = PathBuf::from(std::env::var_os("WINDIR").ok_or("WINDIR")?).join("Fonts/segoeui.ttf");
    let config = NativeUiTextConfig::new(FontSource::file(path)).with_metrics(16.0, 20.0);
    let model = Rc::new(Cell::new(Model::default()));
    let changes = Rc::new(Cell::new(0_u32));
    let state = Rc::clone(&model);
    let count = Rc::clone(&changes);
    let failure = Rc::new(Cell::new(None));
    let unexpected = Rc::clone(&failure);
    let (tree, mut actions) = view(model.get(), &mut UiInputState::default())?;
    let ui = ApplicationUi::new(tree)
        .with_text(config.clone())?
        .with_rebuilding_input(
            WinitUiAdapter::new(UiDpiPolicy::PhysicalPixels)?,
            move |events, input, _| {
                let mut next = state.get();
                for command in events.iter().filter_map(|event| actions.resolve(event)) {
                    match command {
                        Command::Apply => next.applied = true,
                        Command::Grid(value) => next.grid = value,
                        Command::Snap(value) => next.snap = value,
                        Command::Unexpected => {
                            unexpected.set(Some("unexpected command".to_owned()));
                            return Ok(None);
                        }
                    }
                    count.set(count.get() + 1);
                }
                if next == state.get() {
                    return Ok(None);
                }
                let (tree, bindings) = view(next, input)?;
                actions = bindings;
                state.set(next);
                Ok(Some(tree))
            },
        );

    let result = Rc::new(Cell::new(None));
    let outcome = Rc::clone(&result);
    let mut child = None;
    let mut resized = false;
    let commands = Rc::clone(&changes);
    let refused = Rc::clone(&failure);
    let failed = Rc::clone(&failure);
    let access = WindowsTextAccess::new("Название")
        .on_rejected(move |error| refused.set(Some(error.to_string())))
        .with_hidden_window(move |window| {
            if let Some(reason) = failed.take() {
                outcome.set(Some(Err(reason.into())));
                return ControlFlow::Break(());
            }
            let size = window.inner_size();
            if child.is_none() {
                match transport::Client::launch(
                    if mixed {
                        concat!(
                            "$hasEditor = $true\n",
                            include_str!("native_ui_access/probe.ps1")
                        )
                    } else {
                        concat!(
                            "$hasEditor = $false\n",
                            include_str!("native_ui_access/probe.ps1")
                        )
                    },
                    window,
                    [size.width, ROW],
                    Some(size.width + 64),
                    preview,
                ) {
                    Ok(client) => child = Some(client),
                    Err(error) => {
                        outcome.set(Some(Err(error)));
                        return ControlFlow::Break(());
                    }
                }
            }
            if !resized && commands.get() == 1 {
                resized = true;
                let _ = window.request_inner_size(PhysicalSize::new(size.width + 64, size.height));
            }
            match child.as_mut().unwrap().done() {
                Ok(false) => ControlFlow::Continue(Duration::from_millis(20)),
                value => {
                    outcome.set(Some(value));
                    ControlFlow::Break(())
                }
            }
        });
    let frames = Rc::new(Cell::new(0));
    let rendered = Rc::new(Cell::new(None));
    let draw = Rc::clone(&frames);
    let painted = Rc::clone(&rendered);
    let active = Rc::clone(&model);
    let app = Application::new()
        .window(WindowConfig {
            title: "Native controls test".into(),
            width: 480,
            height: 340,
            ..Default::default()
        })
        .ui(ui)
        .on_render(move |_| {
            draw.set(draw.get() + 1);
            painted.set(Some(active.get()));
        });
    if mixed {
        let bounds = |size: Size| Rect {
            origin: Point::new(0, 248),
            size: Size::new(size.width, 64),
        };
        let mut editor = TextEditor::new("е\u{301}🚀", Default::default())?;
        editor.set_focused(true);
        if preview {
            editor.set_preedit("東京", Some((0, 6)))?;
        }
        let input = NativeTextInput::new(editor, config, bounds(Size::new(480, 340)))?;
        app.run_with_accessible_text_input(
            input,
            access.with_ui_controls(),
            bounds,
            |_, response| {
                failure.set(Some(format!("unexpected text change: {response:?}")));
            },
        )?;
    } else {
        app.run_with_accessible_ui(access)?;
    }
    result.take().ok_or("client did not complete")??;
    let expected = Model {
        applied: !preview,
        grid: !preview,
        snap: !preview,
    };
    let expected_count = if preview { 0 } else { 3 };
    if changes.get() != expected_count
        || model.get() != expected
        || rendered.get() != Some(expected)
    {
        return Err("unexpected model, action count or final frame".into());
    }
    println!(
        "Verified {} commands and {} GPU frames in {:?}",
        changes.get(),
        frames.get(),
        started.elapsed()
    );
    Ok(())
}
