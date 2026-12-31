//! Gameplay state. Pointer, keyboard and HUD actions all use the same route.

use std::time::Duration;
use yuyib::{
    prelude::{
        DaylightClock2d, FogFade2d, MapCamera2d, Minimap, MinimapAction, Slider, SliderWheel,
        TileCollision2d, TileFog2d, TileFogLimits2d, TileNavGrid2d, TileRoute2d, TileRouteConfig2d,
        TileRouteOutcome2d, TileVisibility2d, TileVision2d, WorldBounds2d,
    },
    render::RenderViewport,
    ui::{Point, Size, UiCustomEvent, UiImageId, WidgetId},
    ui_render::UiImages,
};

use super::{
    Result,
    terrain::{Cell, DRAWBRIDGE, GRID, LIGHTS, START, Tile, cells, center, index, island},
};

#[path = "model/camera.rs"]
mod camera;
#[path = "model/checkpoint.rs"]
mod checkpoint;
#[path = "model/itinerary.rs"]
mod itinerary;
pub use itinerary::{OrderKey, Stops};
#[path = "model/preview.rs"]
mod preview;
#[path = "model/sky.rs"]
mod sky;
#[path = "model/visibility.rs"]
mod visibility;
pub use checkpoint::MAX_SLOT_BYTES;

pub const MAP: WidgetId = WidgetId::new(10);
pub const TIME: WidgetId = WidgetId::new(37);
pub const CHART: UiImageId = UiImageId::new(1);
pub const STEP: Duration = Duration::from_millis(145);
pub const MAX_WAYPOINTS: usize = 4;
fn home_zoom(view: RenderViewport) -> f32 {
    let aspect = view.width() as f32 / view.height() as f32;
    let relative = aspect / (GRID[0] as f32 / GRID[1] as f32);
    1.65_f32.max(1.05 * relative.max(relative.recip())).min(5.0)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SlotAction {
    Save,
    Load,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Checkpoint(SlotAction),
    Automatic(bool),
    Visit(usize),
    Append,
    Undo,
    Explore,
    Focus,
    Overview,
    FramePath,
    Bridge,
    Pause,
    Stop,
    Replay,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Status {
    pub lit: [bool; 3],
    pub paused: bool,
    pub appending: bool,
    pub raised: bool,
    pub message: &'static str,
    pub feedback: Option<&'static str>,
    pub target: Option<Cell>,
}

impl Status {
    fn visit(&mut self, cell: Cell) {
        if let Some(i) = LIGHTS.iter().position(|&p| p == cell)
            && !self.lit[i]
        {
            self.lit[i] = true;
            self.message = "Маяк зажжён";
        }
    }

    pub fn won(self) -> bool {
        self.lit == [true; 3]
    }
}

pub struct Game {
    pub tiles: Vec<Tile>,
    pub fog: TileFog2d,
    pub fade: FogFade2d,
    pub route: TileRoute2d,
    pub camera: MapCamera2d,
    pub map: Minimap,
    /// Local time of day in quarter hours. Independent of expedition time.
    pub daylight: Slider,
    pub wheel: SliderWheel,
    clock: Option<DaylightClock2d>,
    pub images: UiImages,
    pub view: RenderViewport,
    pub dpi: f32,
    pub indicator_hot: bool,
    pub hover: Option<Cell>,
    pub following: bool,
    /// Reflect the active device without storing it in a checkpoint.
    pub pad_hints: bool,
    pub shift: bool,
    session: u64,
    pub status: Status,
    pub steps: usize,
    pub time: Duration,
    pub request: Option<SlotAction>,
    hint: Option<preview::Hint>,
    nav: TileNavGrid2d,
    chart_edits: Vec<(Point, [u8; 4])>,
    fresh: bool,
}

impl Game {
    pub fn new(view: RenderViewport, images: UiImages) -> Result<Self> {
        let game = Self::island(view, images)?;
        game.publish_chart()?;
        Ok(game)
    }

    // Build in isolation. During a load the image registry still belongs
    // to the live game until every saved field has been validated.
    fn island(view: RenderViewport, images: UiImages) -> Result<Self> {
        let tiles: Vec<_> = cells().map(island).collect();
        let walls = TileCollision2d::new(GRID, tiles.iter().map(|t| t.solid()).collect())?;
        let nav = TileNavGrid2d::from_collision(GRID, &walls)?;
        let route = TileRoute2d::new(
            &nav,
            START,
            TileRouteConfig2d {
                step: STEP,
                ..Default::default()
            },
        )?;
        // The keeper left a chart of the trails. These observers don't
        // participate in live visibility once the expedition starts.
        let limits = TileFogLimits2d::default();
        let mut fog = TileFog2d::new(GRID, limits)?;
        let chart: Vec<_> = cells()
            .filter(|&p| tiles[index(p)].path())
            .map(|cell| TileVision2d { cell, radius: 2 })
            .collect();
        for part in chart.chunks(limits.max_sources) {
            fog.update_with(part, |_| false)?;
        }
        let mut map = Minimap::new(MAP, GRID).expect("fixed island grid");
        map.set_cursor(START);
        let mut daylight = Slider::new(TIME, 24 * 4).expect("quarter hours");
        daylight.set_value(12 * 4);
        let bounds = WorldBounds2d::new([0.0; 2], GRID.map(|n| n as f32))?;
        let mut camera = MapCamera2d::new(bounds, 1.0, 5.0)?;
        camera.focus_at(view, center(START), home_zoom(view));
        let mut game = Self {
            tiles,
            nav,
            chart_edits: Vec::new(),
            route,
            fog,
            fade: FogFade2d::new(Duration::from_millis(160), 512)
                .expect("short visibility transition"),
            map,
            daylight,
            wheel: SliderWheel::default(),
            clock: None,
            images,
            camera,
            view,
            dpi: 1.,
            indicator_hot: false,
            following: true,
            pad_hints: false,
            shift: false,
            session: 0,
            hover: None,
            status: Status {
                feedback: None,
                lit: [false; 3],
                paused: false,
                appending: false,
                raised: false,
                message: "Зажгите три маяка",
                target: None,
            },
            steps: 0,
            time: Duration::ZERO,
            request: None,
            hint: None,
            fresh: false,
        };
        game.reveal(START)?;
        Ok(game)
    }

    pub fn resize(&mut self, view: RenderViewport) {
        let home = self.following && (self.camera.zoom() - home_zoom(self.view)).abs() < 0.001;
        self.view = view;
        self.map.cancel_pointer();
        self.daylight.cancel_pointer();
        self.wheel.clear();
        self.hover = None;
        self.indicator_hot = false;
        if home {
            self.focus();
        } else {
            self.track();
        }
    }

    fn focus(&mut self) {
        self.following = true;
        self.camera.focus_at(
            self.view,
            self.route.position().map(|v| v as f32),
            home_zoom(self.view),
        );
    }

    fn track(&mut self) {
        if self.following {
            let position = self.route.position().map(|v| v as f32);
            self.camera
                .focus_at(self.view, position, self.camera.zoom());
        }
    }

    pub fn pick(&self, cursor: [f64; 2]) -> Option<Cell> {
        let [x, y] = self.camera.world_at(self.view, cursor)?;
        // The tall visible tower is part of the target, not a way to
        // accidentally select the tile one row behind it.
        for cell in LIGHTS {
            let [cx, cy] = center(cell);
            if (x - cx).abs() < 0.45 && (-1.9..0.2).contains(&(y - cy)) {
                return Some(cell);
            }
        }
        Some([x.floor() as u32, y.floor() as u32])
    }

    pub fn map_event(&mut self, event: UiCustomEvent) {
        if self.status.paused || self.status.won() {
            self.map.cancel_pointer();
            return;
        }
        match self.map.handle(event) {
            Some(MinimapAction::Select(cell)) => self.travel(cell),
            Some(MinimapAction::PanTo(cell)) => {
                self.following = false;
                self.camera.focus_at(
                    self.view,
                    center(cell),
                    self.camera.zoom().max(home_zoom(self.view)),
                );
            }
            None => {}
        }
    }

    pub fn command(&mut self, command: Command) {
        if command == Command::FramePath && self.route.destination().is_none() {
            return;
        }
        if let Command::Visit(i) = command
            && (self.status.paused || self.status.lit.get(i) != Some(&false))
        {
            return;
        }
        self.status.feedback = None;
        match command {
            Command::Checkpoint(action) => self.request = Some(action),
            Command::Automatic(enabled) => self.set_automatic(enabled),
            Command::Focus => {
                self.focus();
                self.map.set_cursor(self.route.cell());
            }
            Command::Overview => {
                self.camera.reset();
                self.following = false;
            }
            Command::FramePath => self.frame_path(),
            Command::Visit(i) => self.travel(LIGHTS[i]),
            Command::Append => self.toggle_append(),
            Command::Undo => self.undo_last(),
            Command::Explore => self.explore(),
            Command::Bridge if !self.status.paused && !self.status.won() => self.toggle_bridge(),
            Command::Replay if self.status.won() => {
                let hints = self.pad_hints;
                let (time, clock) = (self.daylight.value(), self.clock);
                *self = Self::new(self.view, self.images.clone()).expect("same island and chart");
                self.pad_hints = hints;
                self.daylight.set_value(time);
                self.clock = clock;
            }
            Command::Pause if !self.status.won() => {
                if self.status.appending {
                    self.status.appending = false;
                    self.status.message = "В пути";
                }
                self.status.paused = !self.status.paused;
                self.fresh = true;
                self.map.cancel_pointer();
                self.daylight.cancel_pointer();
                self.wheel.clear();
            }
            Command::Stop if !self.status.won() && !self.status.paused => {
                self.route.cancel();
                self.status.appending = false;
                self.status.target = None;
                self.status.message = "Путь отменён";
                self.track();
            }
            _ => {}
        }
    }

    fn toggle_bridge(&mut self) {
        if self.route.cell() == DRAWBRIDGE {
            self.status.message = "Сначала сойдите с моста";
            return;
        }
        self.status.raised = !self.status.raised;
        if self.status.raised {
            self.nav
                .set_obstacle(1, DRAWBRIDGE)
                .expect("one known blocker");
            self.status.message = "Мост поднят";
        } else {
            self.nav.remove_obstacle(1);
            self.status.message = "Мост опущен";
        }
        // A known topology change warrants an immediate preview. Ordinary
        // motion only rechecks the cell being entered.
        if self.route.destination().is_some() {
            let stops = self.stops();
            let before = self.route.remaining().len();
            let plan = self
                .route
                .move_via_where(&self.nav, stops.as_slice(), |p| self.fog.is_explored(p))
                .expect("same chart");
            match plan.outcome {
                TileRouteOutcome2d::Ready(0) => {
                    // Dropping an obstructed partial step can complete a
                    // pending return to the last reached cell immediately.
                    self.status.appending = false;
                    self.status.message = "На месте";
                }
                TileRouteOutcome2d::Ready(n) if n != before => self.status.message = "Путь изменён",
                TileRouteOutcome2d::Ready(_) => {}
                _ => {
                    self.route.cancel();
                    self.status.appending = false;
                    self.status.message = "Путь перекрыт";
                }
            }
            self.status.target = self.route.destination();
            self.track();
        }
    }

    pub fn travel(&mut self, goal: Cell) {
        if self.status.paused || self.status.won() {
            return;
        }
        self.status.feedback = None;
        if !self.fog.is_explored(goal) {
            self.status.message = "Сначала разведайте путь";
            return;
        }
        match self.request_stops(goal) {
            Ok(stops) => {
                let message = if self.extending() {
                    "Точка добавлена"
                } else {
                    "В пути"
                };
                self.set_course(stops, message);
            }
            Err(message) => self.status.message = message,
        }
    }

    fn follow_target(&mut self, goal: Cell) {
        self.session = self.session.wrapping_add(1);
        // A new trip must discard the time spent idle. Repeating an order
        // or choosing a detour mid-step must not freeze the current frame.
        self.fresh |= self.status.target.is_none() && self.route.destination().is_some();
        self.status.target = self.route.destination();
        self.map.set_cursor(goal);
        self.following = true;
        self.track();
    }

    pub fn moving(&self) -> bool {
        !self.status.paused && self.route.destination().is_some()
    }

    pub fn tick(&mut self, delta: Duration) -> Result<()> {
        // Never charge a new route (or a resumed one) for idle window time.
        if std::mem::take(&mut self.fresh) || self.status.paused {
            return Ok(());
        }
        if !self.travelling() {
            if self.fade.is_active() {
                self.advance_transitions(delta);
                self.flush_chart()?;
            }
            return Ok(());
        }
        // Predict the stopping cell without applying a later beacon's
        // vision to earlier steps of the same frame.
        let mut preview = self.status;
        let mut to_next = STEP - self.route.segment_elapsed();
        let frame = self.route.advance_until(
            &self.nav,
            delta,
            |cell| self.fog.is_explored(cell),
            |cell| {
                preview.visit(cell);
                preview.won()
            },
        )?;
        let travelled = delta - frame.dropped;
        self.time = self.time.saturating_add(travelled);
        self.travel_time(travelled);
        let mut lit_on_arrival = false;
        // Account for each crossing at its exact time, even in a long frame.
        // The last fade may finish after arrival, without running the clock.
        let mut left = if frame.arrived || preview.won() {
            delta
        } else {
            travelled
        };
        for cell in frame.entered {
            self.advance_transitions(to_next);
            left = left.saturating_sub(to_next);
            to_next = STEP;
            self.steps = self.steps.saturating_add(1);
            let before = self.status.lit;
            self.status.visit(cell);
            lit_on_arrival = self.status.lit != before;
            self.reveal(cell)?;
            self.collect_chart_changes();
        }
        self.advance_transitions(left);
        self.flush_chart()?;
        self.track();
        if self.status.won() {
            self.status.message = "Все маяки горят!";
            self.command(Command::Overview);
        } else if frame.arrived && !lit_on_arrival {
            self.status.message = "На месте";
        }
        self.status.target = self.route.destination();
        Ok(())
    }
}
