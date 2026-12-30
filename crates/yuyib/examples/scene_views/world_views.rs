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
    steps: Option<usize>,
}

impl Pages {
    fn selected_exit(&self) -> Option<(usize, [u32; 2])> {
        let c = &self.floors[self.current].controls;
        c.exits.get(&c.selected.get()?).copied()
    }

    fn title(&self) -> String {
        let steps = self
            .steps
            .map_or_else(String::new, |n| format!("    Шагов  {n}"));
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

    fn change(&mut self, code: KeyCode, parent: Option<RenderViewport>) -> bool {
        let here = &self.floors[self.current];
        let last = self.floors.len() - 1;
        let (next, landing) = match code {
            KeyCode::PageUp => ((self.current + 1).min(last), None),
            KeyCode::PageDown => (self.current.saturating_sub(1), None),
            KeyCode::Enter => {
                let Some((to, cell)) = self.selected_exit() else {
                    return false;
                };
                let Some(viewport) = parent else { return false };
                (to, Some((viewport, cell)))
            }
            _ => return false,
        };
        if next == self.current {
            return false;
        }
        let cursor = here.controls.pointer;
        self.floors[self.current].controls.panning = false;
        self.current = next;
        let controls = &mut self.floors[next].controls;
        controls.panning = false;
        controls.pointer = cursor;
        if let Some((view, cell)) = landing {
            controls.show(Mode::Split);
            controls.select_cell(view, cell);
            let mut orbit = controls.orbit.get();
            orbit.center = cell.map(|n| n as f32 + 0.5);
            orbit.zoom = orbit.zoom.max(2.4);
            controls.orbit.set(orbit);
        }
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
            && let Some(code @ (KeyCode::PageUp | KeyCode::PageDown | KeyCode::Enter)) =
                navigation::command(event.physical_key, &event.logical_key)
        {
            if !event.repeat && self.change(code, parent.get()) {
                ctx.set_title(&self.title());
                ctx.request_redraw();
            }
            return;
        }
        let selection = self.floors[self.current].controls.selected.get();
        self.floors[self.current].controls.event(parent, event, ctx);
        if self.floors[self.current].controls.selected.get() != selection {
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
        for level in building.levels {
            let Preview {
                world,
                layers,
                mut controls,
                outline,
            } = Preview::new(level.map, mode)?;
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
            steps: building.steps,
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
