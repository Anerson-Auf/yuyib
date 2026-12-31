//! Each floor keeps its own cameras, world, cached GPU uploads and selection.
//! Only the visible pair of views contributes to the current frame.
use super::{
    CLEAR, Controls, HEIGHT, KeyCode, Mode, OffscreenRenderer, Preview, RenderLoop, RenderViewport,
    Result, ViewLayers, WIDTH, WindowConfig, WindowEvent, World, capture_views, navigation,
    selection::Outline, world_file::Building,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use yuyib::{
    app::{Application, ViewError, ViewLayer, ViewRect, WindowEventContext},
    profile_2d::world_file::Location,
    render::RenderFrame,
};

#[cfg(test)]
#[path = "world_preview_tests.rs"]
mod tests;

struct Page {
    id: String,
    world: World,
    controls: Controls,
    outline: Outline,
}

struct Pages {
    floors: Vec<Page>,
    current: usize,
    route: Vec<Location>,
    blocked_route: bool,
    step: Option<usize>,
}

impl Pages {
    fn selected_exit(&self) -> Option<(usize, [u32; 2])> {
        let c = &self.floors[self.current].controls;
        c.exits.get(&c.selected.get()?).copied()
    }

    fn title(&self) -> String {
        let steps = match (self.route.len().checked_sub(1), self.step) {
            (Some(last), Some(i)) => {
                let (_, [x, y]) = self.route[i];
                format!("    Шаг {i} / {last}  ({x}, {y})    Пробел и Backspace")
            }
            (Some(last), None) => format!("    Шагов  {last}    Пробел   маршрут"),
            _ if self.blocked_route => "    Маршрут перекрыт".to_owned(),
            _ => String::new(),
        };
        let action = self.selected_exit().map_or_else(
            || "ЛКМ по синей метке".to_owned(),
            |(i, [x, y])| format!("Enter   переход на {} ({x}, {y})", self.floors[i].id),
        );
        format!(
            "Yuyib    {}    {} / {}{}    {action}    PgUp и PgDn   этаж    Tab   вид    Home   сброс",
            self.floors[self.current].id,
            self.current + 1,
            self.floors.len(),
            steps
        )
    }

    fn switch(&mut self, next: usize) -> &mut Controls {
        let here = &mut self.floors[self.current].controls;
        here.panning = false;
        let pointer = here.pointer;
        self.current = next;
        let controls = &mut self.floors[next].controls;
        controls.panning = false;
        controls.pointer = pointer;
        controls
    }

    fn land(&mut self, at: Location, view: RenderViewport, mode: Mode) {
        let (floor, cell) = at;
        let c = self.switch(floor);
        c.show(mode);
        c.select_cell(view, cell);
        let mut orbit = c.orbit.get();
        orbit.center = cell.map(|n| n as f32 + 0.5);
        orbit.zoom = orbit.zoom.max(2.4);
        c.orbit.set(orbit);
    }

    // Scrub the authored path. Rewinding never creates a reverse exit.
    fn seek(&mut self, index: usize, view: RenderViewport) -> bool {
        let Some(&at) = self.route.get(index) else {
            return false;
        };
        let mode = self.floors[self.current].controls.mode;
        self.land(at, view, mode);
        self.step = Some(index);
        true
    }

    fn change(&mut self, code: KeyCode, parent: Option<RenderViewport>) -> bool {
        let last = self.floors.len() - 1;
        let next = match code {
            KeyCode::Space | KeyCode::Backspace => {
                let Some(view) = parent else { return false };
                let step = if code == KeyCode::Space {
                    Some(self.step.map_or(0, |i| i + 1))
                } else {
                    self.step.unwrap_or(self.route.len()).checked_sub(1)
                };
                return step.is_some_and(|i| self.seek(i, view));
            }
            KeyCode::PageUp => (self.current + 1).min(last),
            KeyCode::PageDown => self.current.saturating_sub(1),
            KeyCode::Enter => {
                let Some((to, cell)) = self.selected_exit() else {
                    return false;
                };
                let Some(viewport) = parent else { return false };
                self.step = None;
                self.land((to, cell), viewport, Mode::Split);
                return true;
            }
            _ => return false,
        };
        if next == self.current {
            return false;
        }
        self.step = None;
        self.switch(next);
        true
    }

    fn event(
        &mut self,
        parent: &Cell<Option<RenderViewport>>,
        event: &WindowEvent,
        ctx: &mut WindowEventContext,
    ) {
        if let WindowEvent::KeyboardInput { event, .. } = event
            && event.state.is_pressed()
            && let Some(
                code @ (KeyCode::PageUp
                | KeyCode::PageDown
                | KeyCode::Enter
                | KeyCode::Space
                | KeyCode::Backspace),
            ) = navigation::command(event.physical_key, &event.logical_key)
        {
            let scrub = matches!(code, KeyCode::Space | KeyCode::Backspace);
            if (!event.repeat || scrub) && self.change(code, parent.get()) {
                ctx.set_title(&self.title());
                ctx.request_redraw();
            }
            return;
        }
        let selection = self.floors[self.current].controls.selected.get();
        self.floors[self.current].controls.event(parent, event, ctx);
        if self.floors[self.current].controls.selected.get() != selection {
            self.step = None;
            ctx.set_title(&self.title());
        }
    }
}

struct Visible {
    pairs: Vec<ViewLayers<World>>,
    redraw: bool,
}

impl ViewLayer<Pages> for Visible {
    type Snapshot = usize;
    type Error = ViewError;

    fn extract(
        &mut self,
        pages: &mut Pages,
        view: RenderViewport,
    ) -> std::result::Result<usize, ViewError> {
        let i = pages.current;
        let page = &mut pages.floors[i];
        page.outline
            .sync(&mut page.world, page.controls.selected.get());
        self.pairs[i].prepare(&mut page.world, view)?;
        Ok(i)
    }

    fn draw(
        &mut self,
        frame: &mut RenderFrame<'_>,
        i: usize,
    ) -> std::result::Result<(), ViewError> {
        self.pairs[i].draw(frame)?;
        self.redraw = self.pairs[i].needs_redraw();
        Ok(())
    }

    fn needs_redraw(&self) -> bool {
        self.redraw
    }
}

pub(super) struct WorldPreview {
    pages: Pages,
    layers: ViewLayers<Pages>,
}

impl WorldPreview {
    pub fn new(building: Building, mode: Mode) -> Result<Self> {
        let mut floors = Vec::new();
        let mut pairs = Vec::new();
        for mut level in building.levels {
            let frame = super::map::material(&mut level.map.models, [0.03, 0.94, 1.0])?;
            let Preview {
                mut world,
                layers,
                mut controls,
                outline,
            } = Preview::new(level.map, mode)?;
            outline.add_volume(&mut world, frame);
            controls.exits = level.exits;
            floors.push(Page {
                id: level.id,
                world,
                controls,
                outline,
            });
            pairs.push(layers);
        }
        let pages = Pages {
            floors,
            current: building.current,
            route: building.route,
            blocked_route: building.blocked_route,
            step: None,
        };
        let mut layers = ViewLayers::default();
        layers.add(
            "active floor",
            ViewRect::FULL,
            Visible {
                pairs,
                redraw: false,
            },
        )?;
        Ok(Self { pages, layers })
    }

    pub fn start(&mut self, step: Option<usize>) -> Result<()> {
        let p = &mut self.pages;
        let last = p.route.len().checked_sub(1);
        if p.blocked_route {
            if step.is_some() {
                return Err("--step is unavailable while the route is blocked".into());
            }
            println!("Route blocked by temporary obstacles");
        }
        if let Some(i) = step {
            let end = last.ok_or("--step requires a world route")?;
            if !p.seek(i, RenderViewport::new(0, 0, WIDTH, HEIGHT)?) {
                return Err(format!("step {i} outside 0..={end}").into());
            }
            let (_, [x, y]) = p.route[i];
            println!("Route step {i} of {end} at {x},{y}");
        }
        let current = &p.floors[p.current].id;
        println!("Level {current} of {} floors", p.floors.len());
        if let Some(steps) = last {
            println!("Route length {steps} steps");
        }
        Ok(())
    }

    pub fn capture(&mut self, target: &mut OffscreenRenderer) -> Result<Vec<u8>> {
        capture_views(&mut self.layers, &mut self.pages, target)
    }

    pub fn run(self) -> Result<()> {
        let title = self.pages.title();
        let pages = Rc::new(RefCell::new(self.pages));
        let parent = Rc::new(Cell::new(None));
        let displayed = Rc::clone(&parent);
        Application::new()
            .view_layers(Rc::clone(&pages), self.layers)
            .render_loop(RenderLoop::OnDemand)
            .window(WindowConfig {
                title,
                width: WIDTH,
                height: HEIGHT,
                ..Default::default()
            })
            .clear_color(CLEAR)
            .on_render(move |frame| displayed.set(Some(frame.viewport())))
            .on_window_event(move |event, ctx| pages.borrow_mut().event(&parent, event, ctx))
            .run()?;
        Ok(())
    }
}
