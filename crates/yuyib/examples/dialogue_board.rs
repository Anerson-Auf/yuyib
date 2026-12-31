//! An interactive editor for bounded .ydialogue files, with an isolated play-through.
//!
//! cargo run --locked -p yuyib --no-default-features --features dialogue-json,ui --example dialogue_board
//! Append -- --check to validate the built-in story without a window or GPU.

use control::{CANVAS, MINT};
use fields::Session;
use model::Board;
use options::Mode;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};
use yuyib::{
    app::{Application, ApplicationError, ApplicationUi, ApplicationUiLayer, NativeUiTextConfig},
    gameplay::dialogue::json::DialogueFile,
    input::{UiDpiPolicy, WinitUiAdapter},
    platform::{
        WindowConfig,
        winit::{event::WindowEvent, keyboard::ModifiersState},
    },
    render::{ClearColor, RenderFrame, RendererOptions, SurfaceColorFormat},
    ui::{Color, Size, UiBehaviorRegistry},
    ui_render::{UiBorder, UiCustomPaintRegistry, UiVisualStyle},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[path = "dialogue_board/atlas.rs"]
mod atlas;
#[path = "dialogue_board/camera.rs"]
mod camera;
#[path = "dialogue_board/check.rs"]
mod check;
#[path = "dialogue_board/control.rs"]
mod control;
#[path = "dialogue_board/edges.rs"]
mod edges;
#[path = "dialogue_board/fields.rs"]
mod fields;
#[path = "dialogue_board/graph.rs"]
mod graph;
#[path = "dialogue_board/history.rs"]
mod history;
#[path = "dialogue_board/input.rs"]
mod input;
#[path = "dialogue_board/inspector.rs"]
mod inspector;
#[path = "dialogue_board/layout.rs"]
mod layout;
#[path = "dialogue_board/lines.rs"]
mod lines;
#[path = "dialogue_board/modal.rs"]
mod modal;
#[path = "dialogue_board/model.rs"]
mod model;
#[path = "dialogue_board/options.rs"]
mod options;
#[path = "dialogue_board/paint.rs"]
mod paint;
#[path = "dialogue_board/panels.rs"]
mod panels;
#[path = "dialogue_board/play.rs"]
mod play;
#[cfg(all(windows, feature = "windows-accessibility"))]
#[path = "dialogue_board/probe.rs"]
mod probe;
#[path = "dialogue_board/rules.rs"]
mod rules;
#[path = "dialogue_board/search.rs"]
mod search;
#[path = "dialogue_board/sheet.rs"]
mod sheet;
#[path = "dialogue_board/storage.rs"]
mod storage;
#[cfg(test)]
#[path = "dialogue_board/tests.rs"]
mod tests;
#[path = "dialogue_board/tips.rs"]
mod tips;
#[path = "dialogue_board/walk.rs"]
mod walk;

const BACKGROUND: ClearColor = ClearColor::linear(0.04, 0.07, 0.12, 1.);
fn renderer_options() -> RendererOptions {
    RendererOptions {
        surface_format: SurfaceColorFormat::Unorm8,
        ..Default::default()
    }
}

struct Editor {
    ui: ApplicationUi,
    state: Rc<RefCell<Session>>,
    displayed: Rc<Cell<u64>>,
    mods: ModifiersState,
    cursor: Option<[f64; 2]>,
    surface: Size,
    focused: bool,
    confirmation: Option<u64>,
    tips: tips::Tips,
    pending: Option<Box<dyn std::error::Error + Send + Sync>>,
}

impl Editor {
    fn new(board: Board, size: Size, clipboard: bool) -> Result<Self> {
        let state = Rc::new(RefCell::new(Session {
            b: board,
            active: None,
            clipboard,
            visible: false,
        }));
        let displayed = Rc::new(Cell::new(0));
        let paint = state.clone();
        let mut painters = UiCustomPaintRegistry::default();
        painters.on_paint(CANVAS, move |ctx, canvas| {
            paint::draw(&paint.borrow().b, ctx.bounds(), ctx.is_focused(), canvas);
        });
        let mut behavior = UiBehaviorRegistry::default();
        let pointer = state.clone();
        behavior.on_event(CANVAS, move |event| pointer.borrow_mut().b.pointer(event));
        let adapter = WinitUiAdapter::new(UiDpiPolicy::LogicalPixels { scale_factor: 1. })?;
        let source = state.clone();
        let revision = displayed.clone();
        let style = UiVisualStyle::default()
            .with_control_tints(Color::rgba(132, 222, 230, 30), Color::rgba(7, 18, 33, 66))
            .with_focus_outline(Some(UiBorder::new(MINT, 2)?));
        let ui = ApplicationUi::from_components(
            adapter,
            size,
            move |cmd: Option<control::Trigger>, _, size| {
                let mut session = source.borrow_mut();
                if let Some(trigger) = cmd
                    && trigger.revision == session.b.revision
                {
                    session.dispatch(trigger.command);
                }
                let tree = panels::view(&mut session.b, size);
                revision.set(session.b.revision);
                Ok(tree)
            },
        )?
        .with_custom_paint(painters)
        .with_behaviors(behavior)
        .with_visual_style(style)
        .with_text(NativeUiTextConfig::new(fields::font()?))?;
        Ok(Self {
            ui,
            state,
            displayed,
            surface: size,
            mods: ModifiersState::empty(),
            cursor: None,
            focused: true,
            confirmation: None,
            tips: tips::Tips::default(),
            pending: None,
        })
    }

    fn refresh(&self) {
        if self.displayed.get() != self.state.borrow().b.revision {
            self.ui
                .component_refresh()
                .expect("board components")
                .request();
        }
    }

    fn update(&mut self, physical: Size, delta: Duration) -> Result<bool> {
        if let Some(e) = self.pending.take() {
            return Err(e);
        }
        self.surface = physical;
        let size = self.ui.scale().logical_size(physical)?;
        self.refresh();
        let animate = self.ui.update_input(physical, delta)?;
        self.refresh();
        self.ui.layout_for(size)?;
        // A close prompt can be cancelled and reopened between two frames.
        // Its meaning alone cannot identify the new focus scope.
        let confirm = {
            let state = self.state.borrow();
            state.b.confirm.map(|_| state.b.revision)
        };
        if confirm.is_some() && self.confirmation != confirm && !panels::split(size).tiny {
            self.ui
                .focus_control(physical, yuyib::ui::WidgetId::new(51))?;
        }
        self.confirmation = if panels::split(size).tiny {
            None
        } else {
            confirm
        };
        self.state.borrow_mut().sync(&self.ui, size)?;
        let state = self.state.borrow();
        if state.b.confirm.is_some() || state.b.field.is_some() || !self.focused {
            self.tips.clear();
        } else {
            self.tips
                .update(&self.ui, state.b.play.is_some(), std::time::Instant::now());
        }
        Ok(animate || self.state.borrow().b.exit)
    }

    fn draw(&mut self, frame: &mut RenderFrame<'_>) -> Result<()> {
        match self.tips.visible() {
            Some(tip) => self.ui.render_with_tooltip(frame, tip)?,
            None => self.ui.render_to_frame(frame)?,
        };
        let mut session = self.state.borrow_mut();
        if session.visible
            && let Some(a) = session.active.as_mut()
        {
            a.input.draw(frame)?;
        }
        Ok(())
    }
}

impl ApplicationUiLayer for Editor {
    fn ui(&self) -> &ApplicationUi {
        &self.ui
    }
    fn ui_mut(&mut self) -> &mut ApplicationUi {
        &mut self.ui
    }
    fn window_event(&mut self, event: &WindowEvent) -> bool {
        self.event(event)
    }
    fn update_ui(
        &mut self,
        size: Size,
        delta: Duration,
    ) -> std::result::Result<bool, ApplicationError> {
        self.update(size, delta).map_err(ApplicationError::UiLayer)
    }
    fn draw_ui(
        &mut self,
        frame: &mut RenderFrame<'_>,
    ) -> std::result::Result<(), ApplicationError> {
        self.draw(frame).map_err(ApplicationError::UiLayer)
    }
}

fn main() -> Result<()> {
    let opts = options::parse(std::env::args_os().skip(1))?;
    if opts.mode == Mode::Help {
        println!("{}", options::HELP);
        return Ok(());
    }
    let file = match &opts.input {
        Some(path) => storage::read_dialogue(path)?,
        None => DialogueFile::decode(walk::STORY.as_bytes())?,
    };
    if opts.mode == Mode::Check {
        if opts.input.is_none() {
            println!("{}", walk::check()?);
            println!("{}", check::exercise()?);
        }
        let graph = layout::Layout::new(&file);
        let disconnected = graph.reachable.iter().filter(|v| !**v).count();
        file.build()?;
        println!(
            "{} nodes, {} links, {} unreachable, {} bytes",
            file.nodes.len(),
            graph.edges.len(),
            disconnected,
            file.encode()?.len()
        );
        return Ok(());
    }

    #[cfg(not(all(windows, feature = "windows-accessibility")))]
    if opts.mode == Mode::Probe {
        return Err("--probe requires Windows and windows-accessibility".into());
    }
    let editor = Editor::new(
        Board::new(file, opts.input, opts.out),
        panels::SIZE,
        opts.mode == Mode::Run,
    )?;
    let state = editor.state.clone();
    let overlay = editor.state.clone();
    let app = Application::new()
        .redraw_timer(editor.tips.timer.clone())
        .window(WindowConfig {
            title: "Диалоги    ·    Yuyib".into(),
            width: panels::SIZE.width,
            height: panels::SIZE.height,
            ..Default::default()
        })
        .renderer_options(renderer_options())
        .clear_color(BACKGROUND)
        .on_window_event(move |event, ctx| {
            let mut session = state.borrow_mut();
            if session.b.exit {
                ctx.request_exit();
            } else if matches!(event, WindowEvent::CloseRequested) && !session.b.try_close() {
                ctx.prevent_close();
            }
        })
        .ui_layer(editor);
    #[cfg(all(windows, feature = "windows-accessibility"))]
    if opts.mode == Mode::Probe {
        return probe::run(app, overlay);
    }
    #[cfg(all(windows, feature = "windows-accessibility"))]
    app.run_with_accessible_text_overlay(overlay, yuyib::app::WindowsTextAccess::new("Диалоги"))?;
    #[cfg(not(all(windows, feature = "windows-accessibility")))]
    app.run_with_text_overlay(overlay)?;
    Ok(())
}
