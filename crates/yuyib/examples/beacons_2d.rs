//! Дальний свет. Explore a charted island and light three beacons.
//!
//! Run with `cargo run --locked -p yuyib --no-default-features --features two-d-runtime,ui --example beacons_2d`.
//! Add `-- --help` for launch options and the features available in this build.
//! Add `-- --check` to complete a deterministic expedition without a window or GPU.
//! F5/F9 use memory by default. Pass `-- --slot <file>` for a persistent local save.
//! Use T for lighting presets, the pause slider for quarter hours, or `-- --time 21:00`.
//! C or `--cycle` advances the light by one hour per second of travel.
//! Opt into controller input with feature `gamepad-2d` and `--gamepad`, or
//! sound effects with feature `audio` and `--sound`. Both are off by default.

use std::{cell::RefCell, rc::Rc, time::Duration};
use yuyib::{
    app::{Application, ApplicationError, ApplicationUi, ApplicationUiError, ApplicationUiLayer},
    platform::{WindowConfig, winit::event::WindowEvent},
    render::{ClearColor, RenderFrame, RenderViewport, RendererOptions, SurfaceColorFormat},
    ui::{Point, Rect, Size},
    ui_render::{UiImages, UiPaintStats},
};

#[path = "beacons_2d/art.rs"]
mod art;
#[cfg(feature = "audio")]
#[path = "beacons_2d/effects.rs"]
mod effects;
#[path = "beacons_2d/hud.rs"]
mod hud;
#[path = "beacons_2d/input.rs"]
mod input;
#[path = "beacons_2d/journey.rs"]
mod journey;
#[path = "beacons_2d/markers.rs"]
mod markers;
#[path = "beacons_2d/model.rs"]
mod model;
#[path = "beacons_2d/options.rs"]
mod options;
#[cfg(feature = "gamepad-2d")]
#[path = "beacons_2d/pad.rs"]
mod pad;
#[cfg(all(windows, feature = "windows-accessibility"))]
#[path = "beacons_2d/probe.rs"]
mod probe;
#[path = "beacons_2d/slot.rs"]
mod slot;
#[cfg(feature = "audio")]
#[path = "beacons_2d/sound.rs"]
mod sound;
#[path = "beacons_2d/terrain.rs"]
mod terrain;
#[cfg(test)]
#[path = "beacons_2d/tests.rs"]
mod tests;
#[path = "beacons_2d/tips.rs"]
mod tips;
#[path = "beacons_2d/world.rs"]
mod world;

use model::{Command, Game};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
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
    slot: Rc<RefCell<slot::Slot>>,
    ui: ApplicationUi,
    world: world::World,
    displayed: Rc<std::cell::Cell<hud::Announcements>>,
    surface: Size,
    viewport_ready: bool,
    focused: bool,
    occluded: bool,
    resume_frame: bool,
    input_error: Option<ApplicationUiError>,
    #[cfg(feature = "gamepad-2d")]
    pad: Option<pad::Pad>,
    #[cfg(feature = "gamepad-2d")]
    pad_route: Option<u64>,
    #[cfg(feature = "audio")]
    sound: Option<sound::Sound>,
    #[cfg(test)]
    delta: Duration,
}

impl Demo {
    fn new(size: Size) -> Result<Self> {
        let game = Game::new(hud::viewport(size), UiImages::default())?;
        let displayed = Rc::new(std::cell::Cell::new(hud::Announcements::from_game(&game)));
        let world = world::World::new()?;
        let game = Rc::new(RefCell::new(game));
        let ui = hud::build(game.clone(), size, displayed.clone())?;
        Ok(Self {
            game,
            world,
            ui,
            displayed,
            surface: size,
            viewport_ready: true,
            focused: true,
            occluded: false,
            resume_frame: false,
            input_error: None,
            #[cfg(feature = "gamepad-2d")]
            pad: None,
            #[cfg(feature = "gamepad-2d")]
            pad_route: None,
            #[cfg(feature = "audio")]
            sound: None,
            input: input::Input::default(),
            tips: tips::Tips::default(),
            slot: Rc::default(),
            #[cfg(test)]
            delta: Duration::ZERO,
        })
    }

    fn event(&mut self, event: &WindowEvent) -> bool {
        let inactive = !self.focused || self.occluded;
        match event {
            WindowEvent::RedrawRequested => return self.game.borrow().request.is_some(),
            WindowEvent::Focused(focus) => self.focused = *focus,
            WindowEvent::Occluded(hidden) => self.occluded = *hidden,
            WindowEvent::Resized(size) => {
                self.surface = Size::new(size.width, size.height);
                self.viewport_ready = false;
            }
            WindowEvent::ScaleFactorChanged { .. } => self.viewport_ready = false,
            _ => {}
        }
        let resumed = inactive && self.focused && !self.occluded;
        self.resume_frame |= resumed;
        #[cfg(feature = "gamepad-2d")]
        self.pad_event(event);
        let had_tip = self.tips.visible().is_some();
        if self.tips.event(event, self.input.held()) {
            return true;
        }
        // Resolve queued moves and presses before deciding which surface
        // owns the gesture. A paused clock must never scroll or zoom below.
        if matches!(event, WindowEvent::MouseWheel { .. }) {
            if !self.focused || self.occluded || !self.viewport_ready {
                return false;
            }
            if !self.flush_input() {
                return true;
            }
            if self.game.borrow().status.paused {
                let mut game = self.game.borrow_mut();
                let needed = self.input.event(&mut game, &mut self.ui, event, true);
                return needed
                    || had_tip
                    || hud::Announcements::from_game(&game) != self.displayed.get();
            }
        }
        // Deliver a queued chart release with the modifiers that belonged
        // to it, even if Shift comes up before the next redraw.
        if matches!(event, WindowEvent::ModifiersChanged(_))
            && self.viewport_ready
            && !self.flush_input()
        {
            return true;
        }
        let buffered = self.ui.handle_window_event(event);
        // A Tab, click or activation may still be queued when the next
        // arrow arrives. Resolve it before asking which control owns the key.
        if let WindowEvent::KeyboardInput { event, .. } = event
            && event.state.is_pressed()
            && !self.flush_input()
        {
            return true;
        }
        let changed = self.input.event(
            &mut self.game.borrow_mut(),
            &mut self.ui,
            event,
            self.viewport_ready,
        );
        changed || buffered || (resumed && self.game.borrow().fade.is_active())
    }

    fn flush_input(&mut self) -> bool {
        if self.input_error.is_some() || self.surface.width == 0 || self.surface.height == 0 {
            return false;
        }
        self.input_error = self.ui.update_input(self.surface, Duration::ZERO).err();
        self.clear_stale_wheel();
        self.input_error.is_none()
    }

    fn clear_stale_wheel(&self) {
        if self
            .ui
            .input_state()
            .is_none_or(|s| s.focused() != Some(model::TIME) || s.hovered() != Some(model::TIME))
        {
            self.game.borrow_mut().wheel.clear();
        }
    }

    fn update(&mut self, size: Size, delta: Duration) -> Result<()> {
        if let Some(error) = self.input_error.take() {
            return Err(error.into());
        }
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
        self.surface = size;
        self.viewport_ready = true;
        self.ui.update_input(size, delta)?;
        #[cfg(feature = "gamepad-2d")]
        self.gamepad_input(size)?;
        let now = std::time::Instant::now();
        self.clear_stale_wheel();
        let mut game = self.game.borrow_mut();
        let hints = game.pad_hints;
        let loaded = self.slot.borrow_mut().update(&mut game, now);
        if loaded {
            game.pad_hints = hints;
            #[cfg(feature = "gamepad-2d")]
            {
                self.pad_route = if hints { game.session() } else { None };
            }
            self.input = input::Input::default();
            self.ui.discard_pointer_input();
            self.tips.clear();
            self.ui.component_refresh().expect("typed HUD").request();
        }
        if (!self.focused || self.occluded) && game.moving() {
            game.command(Command::Pause);
        }
        game.dpi = scale.factor() as f32;
        let resumed = std::mem::take(&mut self.resume_frame);
        game.tick(if self.focused && !self.occluded && !resumed {
            delta
        } else {
            Duration::ZERO
        })?;
        #[cfg(feature = "gamepad-2d")]
        if self.pad_route != game.session() {
            self.pad_route = None;
        }
        #[cfg(feature = "audio")]
        if let Some(sound) = &mut self.sound
            && let Err(error) = sound.update(&game, loaded)
        {
            eprintln!("Не удалось воспроизвести звук. {error}");
            self.sound = None;
            self.slot.borrow_mut().notify(&mut game, "Звук недоступен");
        }
        self.input.update_hover(&mut game, &self.ui);
        let message = hud::Announcements::from_game(&game);
        let displayed = self.displayed.get();
        if self.input.stale_press(message) {
            self.input.cancel_press(&mut game, &mut self.ui);
            self.tips.clear();
        }
        if displayed != message && self.ui.input_state().is_none_or(|s| s.pressed().is_none()) {
            self.ui.component_refresh().expect("typed HUD").request();
        }
        let clock_panel = game.status.paused && self.focused && !self.occluded;
        drop(game);
        // A command may have replaced or moved the anchor in this frame.
        self.ui.layout_for(logical)?;
        if clock_panel && self.ui.input_state().is_some_and(|s| s.hovered().is_none()) {
            self.ui.refresh_hover(size)?;
        }
        self.tips.update(&self.ui, &mut self.game.borrow_mut(), now);
        if let Some(at) = self.slot.borrow().deadline(now) {
            let timer = &self.tips.timer;
            timer.set_deadline(Some(timer.deadline().map_or(at, |t| t.min(at))));
        }
        Ok(())
    }

    #[cfg(test)]
    fn render(&mut self, frame: &mut RenderFrame<'_>) -> Result<UiPaintStats> {
        let [w, h] = frame.surface_size();
        self.update_ui(Size::new(w, h), self.delta)?;
        self.draw(frame)
    }

    fn draw(&mut self, frame: &mut RenderFrame<'_>) -> Result<UiPaintStats> {
        self.world.render(&self.game.borrow(), frame)?;
        Ok(match self.tips.visible() {
            Some(tip) => self.ui.render_with_tooltip_lines(frame, tip)?,
            None => self.ui.render_to_frame(frame)?,
        })
    }
}

impl ApplicationUiLayer for Demo {
    fn ui(&self) -> &ApplicationUi {
        &self.ui
    }

    fn ui_mut(&mut self) -> &mut ApplicationUi {
        &mut self.ui
    }

    fn window_event(&mut self, event: &WindowEvent) -> bool {
        self.event(event)
    }

    #[cfg(feature = "gamepad-2d")]
    fn poll_input(&mut self, now: std::time::Instant) -> yuyib::app::UiPoll {
        if !self.pad_active() {
            return Default::default();
        }
        self.pad.as_mut().map_or_else(Default::default, |pad| {
            pad.poll(now, &self.ui, &self.game.borrow())
        })
    }

    fn update_ui(
        &mut self,
        size: Size,
        delta: Duration,
    ) -> std::result::Result<bool, ApplicationError> {
        self.update(size, delta)
            .map_err(ApplicationError::UiLayer)?;
        // Inspect the destination *after* input. A button or an assistive
        // action can start motion while an on-demand window was asleep.
        let game = self.game.borrow();
        Ok(game.travelling()
            || (self.focused && !self.occluded && !game.status.paused && game.fade.is_active()))
    }

    fn draw_ui(
        &mut self,
        frame: &mut RenderFrame<'_>,
    ) -> std::result::Result<(), ApplicationError> {
        self.draw(frame)
            .map(|_| ())
            .map_err(ApplicationError::UiLayer)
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
    journey::check(&game)?;
    println!(
        "3/3 beacons, {} steps, {} explored cells",
        game.steps,
        game.fog.stats().explored
    );
    Ok(())
}

impl Demo {
    fn open(&mut self, play: options::Play) {
        let mut game = self.game.borrow_mut();
        if let Some(step) = play.time_step {
            game.daylight.set_value(step);
        }
        game.set_automatic(play.cycle);
        let mut slot = self.slot.borrow_mut();
        if let Some(path) = play.slot
            && let Err(error) = slot.open(path, &mut game)
        {
            eprintln!("Не удалось открыть сохранение. {error}");
            slot.notify(&mut game, "Файл недоступен · только память");
        }
        #[cfg(feature = "gamepad-2d")]
        if play.gamepad {
            match pad::Pad::open() {
                Ok(pad) => self.pad = Some(pad),
                Err(error) => {
                    eprintln!("Не удалось подключить геймпад. {error}");
                    slot.notify(&mut game, "Геймпад недоступен");
                }
            }
        }
        #[cfg(feature = "audio")]
        if play.sound {
            match sound::Sound::open(&game) {
                Ok(sound) => self.sound = Some(sound),
                Err(error) => {
                    eprintln!("Не удалось включить звук. {error}");
                    slot.notify(&mut game, "Звук недоступен");
                }
            }
        }
    }
}

fn main() -> Result<()> {
    use options::Launch;
    let mode = options::parse(std::env::args_os().skip(1))?;
    if matches!(mode, Launch::Help) {
        println!("{}", options::help());
        return Ok(());
    }
    if matches!(mode, Launch::Check) {
        return check();
    }
    #[cfg(all(windows, feature = "windows-accessibility"))]
    let probe = matches!(mode, Launch::Probe);
    let mut demo = Demo::new(hud::SIZE)?;
    if let Launch::Play(play) = mode {
        demo.open(play);
    }
    let slot = demo.slot.clone();
    let app = Application::new()
        .redraw_timer(demo.tips.timer.clone())
        .renderer_options(renderer_options())
        .window(WindowConfig {
            title: "Дальний свет   ·   Yuyib 2D".into(),
            width: hud::SIZE.width,
            height: hud::SIZE.height,
            ..Default::default()
        })
        .clear_color(BACKGROUND)
        .ui_layer(demo);
    #[cfg(all(windows, feature = "windows-accessibility"))]
    if probe {
        return probe::run(app);
    }
    #[cfg(all(windows, feature = "windows-accessibility"))]
    let run = app.run_with_accessible_ui(yuyib::app::WindowsTextAccess::new("Дальний свет"));
    #[cfg(not(all(windows, feature = "windows-accessibility")))]
    let run = app.run();
    let saved = slot.borrow_mut().finish();
    run?;
    saved?;
    Ok(())
}
