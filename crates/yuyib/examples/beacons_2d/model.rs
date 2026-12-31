//! Gameplay state. Pointer, keyboard and HUD actions all use the same route.

use std::time::Duration;
use yuyib::{
    prelude::{
        DaylightClock2d, MapCamera2d, Minimap, MinimapAction, Slider, SliderWheel, TileCollision2d,
        TileFog2d, TileFogLimits2d, TileNavGrid2d, TileRoute2d, TileRouteConfig2d,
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

#[path = "model/checkpoint.rs"]
mod checkpoint;
#[path = "model/preview.rs"]
mod preview;
#[path = "model/sky.rs"]
mod sky;
pub use checkpoint::MAX_SLOT_BYTES;

pub const MAP: WidgetId = WidgetId::new(10);
pub const TIME: WidgetId = WidgetId::new(37);
pub const CHART: UiImageId = UiImageId::new(1);
pub const STEP: Duration = Duration::from_millis(145);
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
    Explore,
    Focus,
    Overview,
    Bridge,
    Pause,
    Stop,
    Replay,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Status {
    pub lit: [bool; 3],
    pub paused: bool,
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
    pub route: TileRoute2d,
    pub camera: MapCamera2d,
    pub map: Minimap,
    /// Local time of day in quarter hours. Independent of expedition time.
    pub daylight: Slider,
    pub wheel: SliderWheel,
    clock: Option<DaylightClock2d>,
    pub images: UiImages,
    pub view: RenderViewport,
    pub hover: Option<Cell>,
    pub following: bool,
    /// Reflect the active device without storing it in a checkpoint.
    pub pad_hints: bool,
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
            map,
            daylight,
            wheel: SliderWheel::default(),
            clock: None,
            images,
            camera,
            view,
            following: true,
            pad_hints: false,
            hover: None,
            status: Status {
                feedback: None,
                lit: [false; 3],
                paused: false,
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

    fn publish_chart(&self) -> Result<()> {
        let pixels: Vec<_> = cells().flat_map(|cell| self.pixel(cell)).collect();
        self.images
            .insert_rgba8(CHART, Size::new(GRID[0], GRID[1]), &pixels)?;
        Ok(())
    }

    fn reveal(&mut self, cell: Cell) -> Result<()> {
        let mut sources = [TileVision2d { cell, radius: 10 }; 4];
        let mut count = 1;
        for (lit, cell) in self.status.lit.into_iter().zip(LIGHTS) {
            if lit {
                sources[count] = TileVision2d { cell, radius: 6 };
                count += 1;
            }
        }
        self.fog
            .update_with(&sources[..count], |p| self.tiles[index(p)].opaque())?;
        Ok(())
    }

    pub(super) fn pixel(&self, cell: Cell) -> [u8; 4] {
        let visibility = self.fog.visibility(cell);
        let [r, g, b]: [u8; 3] = match self.tiles[index(cell)] {
            Tile::Sea => [29, 100, 129],
            Tile::Pine => [26, 72, 75],
            Tile::Rock => [85, 111, 121],
            Tile::Grass => [72, 154, 119],
            Tile::Trail => [211, 170, 104],
            Tile::Bridge => [241, 150, 73],
        };
        match visibility {
            Some(TileVisibility2d::Visible) => [r, g, b, 255],
            Some(TileVisibility2d::Explored) => [r / 2, g / 2 + 8, b / 2 + 20, 255],
            _ => [13, 29, 47, 255],
        }
    }

    fn collect_chart_changes(&mut self) {
        for (cell, _) in self.fog.changes() {
            let at = Point::new(cell[0] as i32, cell[1] as i32);
            self.chart_edits.push((at, self.pixel(cell)));
        }
    }

    pub fn resize(&mut self, view: RenderViewport) {
        let home = self.following && (self.camera.zoom() - home_zoom(self.view)).abs() < 0.001;
        self.view = view;
        self.map.cancel_pointer();
        self.daylight.cancel_pointer();
        self.wheel.clear();
        self.hover = None;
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
            Command::Visit(i) => self.travel(LIGHTS[i]),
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
                self.status.paused = !self.status.paused;
                self.fresh = true;
                self.map.cancel_pointer();
                self.daylight.cancel_pointer();
                self.wheel.clear();
            }
            Command::Stop if !self.status.won() && !self.status.paused => {
                self.route.cancel();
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
        if let Some(goal) = self.route.destination() {
            let before = self.route.remaining().len();
            let plan = self
                .route
                .move_to_where(&self.nav, goal, |p| self.fog.is_explored(p))
                .expect("same chart");
            match plan.outcome {
                TileRouteOutcome2d::Ready(n) if n != before => self.status.message = "Путь изменён",
                TileRouteOutcome2d::Ready(_) => {}
                _ => {
                    self.route.cancel();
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
        let result = self
            .route
            .move_to_where(&self.nav, goal, |cell| self.fog.is_explored(cell))
            .expect("charted goal on the same island");
        self.status.message = match result.outcome {
            TileRouteOutcome2d::Ready(n) => {
                self.follow_target(goal);
                if n == 0 {
                    "Вы уже здесь"
                } else {
                    "В пути"
                }
            }
            TileRouteOutcome2d::Unreachable => "Сюда не пройти",
            TileRouteOutcome2d::BudgetExhausted => "Выберите цель поближе",
        };
    }

    fn follow_target(&mut self, goal: Cell) {
        // A new trip must discard the time spent idle. Repeating an order
        // or choosing a detour mid-step must not freeze the current frame.
        self.fresh |= self.status.target.is_none();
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
        if std::mem::take(&mut self.fresh) || !self.moving() {
            return Ok(());
        }
        // Predict the stopping cell without applying a later beacon's
        // vision to earlier steps of the same frame.
        let mut preview = self.status;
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
        let previous_lights = self.status.lit;
        self.chart_edits.clear();
        for cell in frame.entered {
            self.steps = self.steps.saturating_add(1);
            self.status.visit(cell);
            self.reveal(cell)?;
            self.collect_chart_changes();
        }
        // Keep every intermediate discovery. Multiple simulation steps
        // still publish only one image revision for the frame.
        if !self.chart_edits.is_empty() {
            self.images.patch_pixels_rgba8(CHART, &self.chart_edits)?;
        }
        self.track();
        if self.status.won() {
            self.status.message = "Все маяки горят!";
            self.command(Command::Overview);
        } else if frame.arrived && previous_lights == self.status.lit {
            self.status.message = "На месте";
        }
        self.status.target = self.route.destination();
        Ok(())
    }
}
