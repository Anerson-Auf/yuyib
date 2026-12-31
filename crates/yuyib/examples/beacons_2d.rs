//! Дальний свет. Explore a charted island and light three beacons.
//!
//! Run with `cargo run -p yuyib --no-default-features --features two-d-runtime,ui --example beacons_2d`.
//! Add `-- --check` to complete a deterministic expedition without a window or GPU.
//! F5/F9 use memory by default. Pass `-- --slot <file>` for a persistent local save.

use std::{cell::RefCell, rc::Rc, time::Duration};
use yuyib::{
    app::{Application, ApplicationUi},
    platform::{
        WindowConfig,
        winit::event::{ElementState, WindowEvent},
    },
    render::{ClearColor, RenderFrame, RenderViewport, RendererOptions, SurfaceColorFormat},
    ui::{Point, Rect, Size},
    ui_render::{UiImages, UiPaintStats},
};

#[path = "beacons_2d/art.rs"]
mod art;
#[path = "beacons_2d/hud.rs"]
mod hud;
#[path = "beacons_2d/input.rs"]
mod input;
#[path = "beacons_2d/model.rs"]
mod model;
#[path = "beacons_2d/slot.rs"]
mod slot;
#[path = "beacons_2d/terrain.rs"]
mod terrain;
#[cfg(test)]
#[path = "beacons_2d/tests.rs"]
mod tests;
#[path = "beacons_2d/tips.rs"]
mod tips;
#[path = "beacons_2d/world.rs"]
mod world;

use model::{Command, Game, Status};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const BACKGROUND: ClearColor = ClearColor::linear(0.0784, 0.1569, 0.2431, 1.);

// Pixel art, text and UI fills share the offscreen RGBA8 palette.
fn renderer_options() -> RendererOptions {
    RendererOptions {
        surface_format: SurfaceColorFormat::Unorm8,
        ..Default::default()
    }
}

struct Demo {
    game: Rc<RefCell<Game>>,
    input: input::Input,
    tips: tips::Tips,
    slot: slot::Slot,
    ui: ApplicationUi,
    world: world::World,
    displayed: Status,
    pending: bool,
    delta: Duration,
    error: Option<Box<dyn std::error::Error>>,
}

impl Demo {
    fn new(size: Size) -> Result<Self> {
        let game = Game::new(hud::viewport(size), UiImages::default())?;
        let displayed = game.status;
        let world = world::World::new(&game)?;
        let game = Rc::new(RefCell::new(game));
        let ui = hud::build(game.clone(), size)?;
        Ok(Self {
            game,
            world,
            ui,
            displayed,
            input: input::Input::default(),
            tips: tips::Tips::default(),
            slot: slot::Slot::default(),
            pending: false,
            delta: Duration::ZERO,
            error: None,
        })
    }

    fn event(&mut self, event: &WindowEvent) -> bool {
        if matches!(event, WindowEvent::RedrawRequested) {
            // UI commands are drained in render, after this callback. Reserve
            // another frame on activation so an idle window can start walking.
            let game = self.game.borrow();
            return std::mem::take(&mut self.pending) || game.moving() || game.request.is_some();
        }
        if self.tips.event(event, self.input.held()) {
            return true;
        }
        let buffered = self.ui.handle_window_event(event);
        self.pending |= buffered
            && matches!(
                event,
                WindowEvent::MouseInput {
                    state: ElementState::Released,
                    ..
                } | WindowEvent::KeyboardInput { .. }
            );
        self.input
            .event(&mut self.game.borrow_mut(), &mut self.ui, event)
            || buffered
    }

    fn update(&mut self, size: Size, delta: Duration) -> Result<()> {
        // Fit the logical HUD first. Round the shared edge once using the
        // exact same scale as the UI pass. The scene uses physical pixels.
        let scale = self.ui.scale();
        let logical = scale.logical_size(size)?;
        let area = hud::viewport(logical);
        let rect = scale.physical_rect(Rect {
            origin: Point::new(0, 0),
            size: Size::new(area.width(), area.height()),
        })?;
        let view = RenderViewport::new(
            0,
            0,
            rect.size.width.min(size.width).max(1),
            rect.size.height.min(size.height).max(1),
        )?;
        if self.game.borrow().view != view {
            self.game.borrow_mut().resize(view);
        }
        self.ui.update_input(size, delta)?;
        let now = std::time::Instant::now();
        let mut game = self.game.borrow_mut();
        if self.slot.update(&mut game, now) {
            self.input = input::Input::default();
            self.ui.discard_pointer_input();
            self.tips.clear();
            self.ui.component_refresh().expect("typed HUD").request();
        }
        game.tick(delta)?;
        self.input.update_hover(&mut game);
        if self.displayed != game.status
            && self.ui.input_state().is_none_or(|s| s.pressed().is_none())
        {
            self.displayed = game.status;
            self.ui.component_refresh().expect("typed HUD").request();
        }
        drop(game);
        // A command may have replaced or moved the anchor in this frame.
        self.ui.layout_for(logical)?;
        self.tips.update(&self.ui, &self.game.borrow(), now);
        if let Some(at) = self.slot.deadline(now) {
            let timer = &self.tips.timer;
            timer.set_deadline(Some(timer.deadline().map_or(at, |t| t.min(at))));
        }
        Ok(())
    }

    fn render(&mut self, frame: &mut RenderFrame<'_>) -> Result<UiPaintStats> {
        let [w, h] = frame.surface_size();
        self.update(Size::new(w, h), self.delta)?;
        self.world.render(&self.game.borrow(), frame)?;
        Ok(match self.tips.visible() {
            Some(tip) => self.ui.render_with_tooltip(frame, tip)?,
            None => self.ui.render_to_frame(frame)?,
        })
    }
}

fn check() -> Result<()> {
    let mut game = Game::new(hud::viewport(hud::SIZE), UiImages::default())?;
    for (i, p) in terrain::LIGHTS.into_iter().enumerate() {
        game.command(Command::Visit(i));
        let length = game.route.remaining().len();
        for _ in 0..=length {
            game.tick(model::STEP)?;
        }
        if !game.status.lit[i] || game.route.cell() != p {
            return Err("Unreachable beacon".into());
        }
        if i == 0 {
            // Exercise a new session, including previously explored cells.
            let bytes = game.checkpoint()?;
            if bytes.len() > model::MAX_SLOT_BYTES {
                return Err("Checkpoint exceeds its byte limit".into());
            }
            game = Game::new(game.view, UiImages::default())?;
            game.restore(&bytes)?;
        }
    }
    println!(
        "3/3 beacons, {} steps, {} explored cells",
        game.steps,
        game.fog.stats().explored
    );
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let file = match args.as_slice() {
        [] => None,
        [arg] if arg == "--check" => return check(),
        [arg, path] if arg == "--slot" && !path.is_empty() => Some(std::path::PathBuf::from(path)),
        _ => return Err("beacons_2d [--check | --slot <файл>]".into()),
    };
    let mut demo = Demo::new(hud::SIZE)?;
    if let Some(path) = file {
        let mut game = demo.game.borrow_mut();
        if let Err(error) = demo.slot.open(path, &mut game) {
            eprintln!("Не удалось открыть сохранение. {error}");
            demo.slot
                .notify(&mut game, "Файл недоступен · только память");
        }
    }
    let demo = Rc::new(RefCell::new(demo));
    let input = demo.clone();
    let tick = demo.clone();
    let render = demo.clone();
    let timer = demo.borrow().tips.timer.clone();
    let run = Application::new()
        .redraw_timer(timer)
        .renderer_options(renderer_options())
        .window(WindowConfig {
            title: "Дальний свет   ·   Yuyib 2D".into(),
            width: hud::SIZE.width,
            height: hud::SIZE.height,
            ..Default::default()
        })
        .clear_color(BACKGROUND)
        .on_window_event(move |event, ctx| {
            let mut demo = input.borrow_mut();
            if let Some(scale) = ctx.scale_factor()
                && let Err(error) = demo.ui.change_scale(scale)
            {
                demo.error = Some(error.into());
            }
            if demo.error.is_some() {
                ctx.request_exit();
            } else if demo.event(event) {
                ctx.request_redraw();
            }
        })
        .on_frame(move |ctx| tick.borrow_mut().delta = ctx.frame().delta)
        .on_render(move |frame| {
            let mut demo = render.borrow_mut();
            if let Err(error) = demo.render(frame) {
                eprintln!("Не удалось отрисовать остров. {error}");
                demo.error = Some(error);
            }
        })
        .run();
    let saved = demo.borrow_mut().slot.finish();
    run?;
    saved?;
    if let Some(error) = demo.borrow_mut().error.take() {
        return Err(error);
    }
    Ok(())
}
