mod region;
mod route;
use region::Regions;
pub use route::RoutePreview;

use mapkit::{Atlas, Cell, Document, Issue, Layer, Map, Marker, Result, Severity};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Plane {
    Floor,
    Walls,
    Points,
}
impl Plane {
    pub fn index(self) -> usize {
        match self {
            Self::Floor => 0,
            Self::Walls => 1,
            Self::Points => 2,
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Floor => "Пол",
            Self::Walls => "Стены",
            Self::Points => "Точки",
        }
    }
    fn layer(self) -> Option<Layer> {
        match self {
            Self::Floor => Some(Layer::Floor),
            Self::Walls => Some(Layer::Walls),
            Self::Points => None,
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tool {
    Select,
    Brush,
    Rect,
    Fill,
    Erase,
    Pan,
    Region,
    Route,
}
impl Tool {
    pub fn shortcuts() -> [(Self, &'static str, &'static str); 8] {
        [
            (Self::Select, "Выбор", "V"),
            (Self::Brush, "Кисть", "B"),
            (Self::Rect, "Прямоугольник", "R"),
            (Self::Fill, "Заливка", "G"),
            (Self::Erase, "Ластик", "E"),
            (Self::Pan, "Рука", "H"),
            (Self::Region, "Область", "M"),
            (Self::Route, "Маршрут", "P"),
        ]
    }
}

#[derive(Clone)]
struct Snapshot {
    map: Map,
    selected: Option<u32>,
    bytes: usize,
}
impl Snapshot {
    fn new(map: &Map, selected: Option<u32>) -> Self {
        let mut bytes =
            map.width() as usize * map.height() as usize * 2 + map.atlas().bytes().len() + 8192;
        for m in map.markers() {
            bytes += 160 + m.name.len() + m.class.len();
            for (k, v) in &m.fields {
                bytes += 96 + k.len() + v.len()
            }
        }
        Self {
            map: map.clone(),
            selected,
            bytes,
        }
    }
}
#[derive(Default)]
struct History {
    states: VecDeque<Snapshot>,
    bytes: usize,
}
impl History {
    fn push(&mut self, entry: Snapshot) {
        self.bytes += entry.bytes;
        self.states.push_back(entry);
        while self.states.len() > 128 || (self.states.len() > 1 && self.bytes > 32 * 1024 * 1024) {
            self.bytes -= self.states.pop_front().unwrap().bytes;
        }
    }
    fn pop(&mut self) -> Option<Snapshot> {
        let snap = self.states.pop_back()?;
        self.bytes -= snap.bytes;
        Some(snap)
    }
}
struct Gesture {
    initial: Snapshot,
    first: Cell,
    last: Cell,
    mode: Tool,
}
pub struct Editor {
    pub doc: Document,
    pub plane: Plane,
    pub tool: Tool,
    pub route: RoutePreview,
    pub visible: [bool; 3],
    pub selected: Option<u32>,
    pub issues: Vec<Issue>,
    pub errors: usize,
    pub wall_count: usize,
    pub tile_count: usize,
    undo: History,
    redo: History,
    gesture: Option<Gesture>,
    editing: Option<Snapshot>,
    regions: Regions,
}
impl Editor {
    pub fn new(doc: Document) -> Self {
        let mut model = Self {
            doc,
            plane: Plane::Walls,
            tool: Tool::Brush,
            route: RoutePreview::default(),
            visible: [true; 3],
            selected: None,
            issues: Vec::new(),
            errors: 0,
            wall_count: 0,
            tile_count: 0,
            undo: History::default(),
            redo: History::default(),
            gesture: None,
            editing: None,
            regions: Regions::default(),
        };
        model.refresh();
        model
    }
    pub fn map(&self) -> &Map {
        &self.doc.map
    }
    pub fn marker(&self) -> Option<&Marker> {
        self.selected.and_then(|id| self.map().marker(id))
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.states.is_empty() || self.editing.is_some()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.states.is_empty() && self.editing.is_none()
    }
    pub fn drawing(&self) -> bool {
        self.gesture.is_some() || self.regions.dragging.is_some()
    }
    pub fn refresh(&mut self) {
        if self.tool == Tool::Route {
            self.route.refresh(&self.doc.map);
        }
        self.issues = self.map().validate();
        self.errors = self
            .issues
            .iter()
            .filter(|i| i.severity == Severity::Error)
            .count();
        let m = self.map();
        let count = |layer| {
            m.cells()
                .filter(|c| m.tile(layer, *c).is_some_and(|t| t != 0))
                .count()
        };
        let (floor, walls) = (count(Layer::Floor), count(Layer::Walls));
        self.wall_count = walls;
        self.tile_count = floor;
        if self.marker().is_none() {
            self.selected = None
        }
    }
    fn snapshot(&self) -> Snapshot {
        Snapshot::new(self.map(), self.selected)
    }
    fn record(&mut self, prev: Snapshot) {
        if prev.map != *self.map() {
            self.undo.push(prev);
            self.redo = History::default();
            self.refresh()
        }
    }
    pub fn finish(&mut self) {
        self.regions.dragging = None;
        if let Some(g) = self.gesture.take() {
            self.record(g.initial)
        }
        if let Some(before) = self.editing.take() {
            self.record(before)
        }
    }
    pub fn cancel(&mut self) {
        self.route = RoutePreview::Empty;
        self.regions.clear();
        let snapshot = self
            .gesture
            .take()
            .map(|g| g.initial)
            .or_else(|| self.editing.take());
        if let Some(prev) = snapshot {
            self.restore(prev)
        } else {
            self.selected = None
        }
    }
    fn restore(&mut self, prev: Snapshot) {
        self.doc.restore_snapshot(prev.map);
        self.selected = prev.selected;
        self.refresh();
    }
    pub fn undo(&mut self) {
        self.finish();
        self.regions.clear();
        if let Some(back) = self.undo.pop() {
            self.redo.push(self.snapshot());
            self.restore(back)
        }
    }
    pub fn redo(&mut self) {
        self.finish();
        self.regions.clear();
        if let Some(fwd) = self.redo.pop() {
            self.undo.push(self.snapshot());
            self.restore(fwd)
        }
    }
    pub fn set_plane(&mut self, plane: Plane) {
        self.finish();
        self.regions.clear();
        self.plane = plane;
        self.visible[plane.index()] = true;
        if plane == Plane::Points {
            if matches!(self.tool, Tool::Fill | Tool::Rect | Tool::Region) {
                self.tool = Tool::Brush;
            }
        } else {
            self.selected = None
        }
    }
    pub fn set_tool(&mut self, tool: Tool) {
        self.finish();
        self.regions.clear();
        if self.plane == Plane::Points && matches!(tool, Tool::Fill | Tool::Rect | Tool::Region) {
            self.set_plane(Plane::Walls)
        }
        self.tool = tool;
        if tool == Tool::Route {
            self.selected = None;
            self.route.refresh(&self.doc.map);
        }
    }
    pub fn select(&mut self, id: u32) {
        self.finish();
        if self.map().marker(id).is_some() {
            self.set_plane(Plane::Points);
            self.tool = Tool::Select;
            self.selected = Some(id)
        }
    }
    pub fn toggle(&mut self, plane: Plane) {
        self.finish();
        if self.plane == plane {
            self.regions.clear();
        }
        let val = &mut self.visible[plane.index()];
        *val = !*val;
        if plane == Plane::Points && !*val {
            self.selected = None
        }
    }
    pub fn atlas(&mut self, atlas: Atlas) {
        self.finish();
        let previous = self.snapshot();
        self.doc.map.set_atlas(atlas);
        self.record(previous);
    }
    pub fn delete(&mut self) {
        if self.tool == Tool::Route {
            self.route = RoutePreview::Empty;
            return;
        }
        self.finish();
        if let Some(id) = self.selected {
            let previous = self.snapshot();
            self.doc.map.remove_marker(id);
            self.selected = None;
            self.record(previous);
        }
    }
    pub fn move_by(&mut self, dx: i32, dy: i32) -> Result<()> {
        if self.pasting() {
            self.nudge_paste(dx, dy);
            return Ok(());
        }
        if let Some(mut mark) = self.marker().cloned() {
            mark.cell = Cell::new(
                mark.cell
                    .x
                    .saturating_add_signed(dx)
                    .min(self.map().width() - 1),
                mark.cell
                    .y
                    .saturating_add_signed(dy)
                    .min(self.map().height() - 1),
            );
            self.edit(mark)?;
            self.finish()
        }
        Ok(())
    }
    pub fn edit(&mut self, mut mark: Marker) -> Result<()> {
        if self.gesture.is_some() {
            self.finish()
        }
        if self.editing.is_none() {
            self.editing = Some(self.snapshot())
        }
        // Derive references from the start of the field edit, even across an empty name.
        let mut map = self.editing.as_ref().unwrap().map.clone();
        if let (Some(initial), Some(current)) = (map.marker(mark.id), self.map().marker(mark.id))
            && current.name != mark.name
            && initial.name != current.name
        {
            for (key, value) in &mut mark.fields {
                if key.starts_with("ref_")
                    && initial.fields.get(key) == Some(&initial.name)
                    && current.fields.get(key) == Some(value)
                {
                    value.clone_from(&initial.name);
                }
            }
        }
        map.update_marker(mark)?;
        self.doc.map = map;
        self.refresh();
        Ok(())
    }
    pub fn begin(&mut self, cell: Cell, erase: bool) -> Result<()> {
        self.finish();
        if !self.map().contains(cell) {
            return Ok(());
        }
        if self.tool == Tool::Region {
            return self.begin_region(cell, erase);
        }
        if self.tool == Tool::Route {
            self.route.pick(&self.doc.map, cell, erase);
            return Ok(());
        }
        let mut mode = if erase { Tool::Erase } else { self.tool };
        if mode == Tool::Pan {
            return Ok(());
        }
        let mut start = self.snapshot();
        if mode == Tool::Select {
            self.selected = if self.visible[2] {
                self.map().marker_at(cell).map(|p| p.id)
            } else {
                None
            };
            if self.selected.is_none() {
                return Ok(());
            }
            self.plane = Plane::Points;
            start.selected = self.selected;
        }
        if !self.visible[self.plane.index()] {
            return Err("Покажите активный слой перед правкой".into());
        }
        if let Some(layer) = self.plane.layer() {
            match mode {
                Tool::Fill => {
                    fill(&mut self.doc.map, layer, cell);
                    self.record(start);
                    return Ok(());
                }
                Tool::Brush | Tool::Rect | Tool::Erase => {
                    self.doc.map.paint(layer, cell, mode != Tool::Erase);
                }
                _ => {}
            }
        } else if mode == Tool::Erase {
            if let Some(id) = self.map().marker_at(cell).map(|m| m.id) {
                self.doc.map.remove_marker(id);
            }
        } else if mode == Tool::Brush {
            if let Some(mark) = self.map().marker_at(cell) {
                self.selected = Some(mark.id);
            } else {
                self.selected = Some(self.doc.map.add_marker(cell)?);
            }
            mode = Tool::Select;
        }
        self.gesture = Some(Gesture {
            initial: start,
            first: cell,
            last: cell,
            mode,
        });
        self.refresh();
        Ok(())
    }
    pub fn drag(&mut self, cell: Cell) {
        if !self.map().contains(cell) {
            return;
        }
        if self.regions.dragging.is_some() {
            self.drag_region(cell);
            return;
        }
        let Some(g) = self.gesture.as_mut() else {
            return;
        };
        if cell == g.last {
            return;
        }
        let mode = g.mode;
        if let Some(layer) = self.plane.layer() {
            if mode == Tool::Rect {
                self.doc.map = g.initial.map.clone();
                for y in g.first.y.min(cell.y)..=g.first.y.max(cell.y) {
                    for x in g.first.x.min(cell.x)..=g.first.x.max(cell.x) {
                        self.doc.map.paint(layer, Cell::new(x, y), true);
                    }
                }
            } else {
                line(g.last, cell, |c| {
                    self.doc.map.paint(layer, c, mode != Tool::Erase);
                });
            }
        } else if mode == Tool::Select {
            if let Some(mut mark) = self
                .selected
                .and_then(|id| self.doc.map.marker(id))
                .cloned()
            {
                mark.cell = cell;
                self.doc
                    .map
                    .update_marker(mark)
                    .expect("existing in-bounds point");
            }
        } else if mode == Tool::Erase {
            line(g.last, cell, |c| {
                if let Some(id) = self.doc.map.marker_at(c).map(|m| m.id) {
                    self.doc.map.remove_marker(id);
                }
            });
        }
        g.last = cell;
        self.refresh();
    }
}

fn line(a: Cell, b: Cell, mut draw: impl FnMut(Cell)) {
    let (mut x, mut y) = (a.x as i32, a.y as i32);
    let (tx, ty) = (b.x as i32, b.y as i32);
    let (dx, dy) = ((tx - x).abs(), -(ty - y).abs());
    let (sx, sy) = ((tx - x).signum(), (ty - y).signum());
    let mut err = dx + dy;
    loop {
        draw(Cell::new(x as u32, y as u32));
        if x == tx && y == ty {
            break;
        }
        let twice = err * 2;
        if twice >= dy {
            err += dy;
            x += sx;
        }
        if twice <= dx {
            err += dx;
            y += sy;
        }
    }
}

fn fill(map: &mut Map, layer: Layer, first: Cell) {
    let target = map.tile(layer, first);
    let mut queue = VecDeque::from([first]);
    let paint = target == Some(0);
    while let Some(c) = queue.pop_front() {
        if map.tile(layer, c) != target || !map.paint(layer, c, paint) {
            continue;
        }
        for (x, y) in [
            (c.x.wrapping_sub(1), c.y),
            (c.x + 1, c.y),
            (c.x, c.y.wrapping_sub(1)),
            (c.x, c.y + 1),
        ] {
            if x < map.width() && y < map.height() {
                queue.push_back(Cell::new(x, y))
            }
        }
    }
}
