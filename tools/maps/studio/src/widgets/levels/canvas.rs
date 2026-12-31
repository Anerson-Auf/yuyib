use crate::{
    features::levels::{Session, Tool},
    shared::ui::*,
};
use eframe::egui::*;
use mapkit::{
    Result,
    world::{Address, Tile},
};
use std::collections::{BTreeMap, BTreeSet};
use yuyib_profile_2d::{MapCamera2d, WorldBounds2d};
use yuyib_render::RenderViewport;

pub(super) const BLUE: Color32 = Color32::from_rgb(99, 183, 255);
pub(super) const VIOLET: Color32 = Color32::from_rgb(187, 157, 255);
const FLOOR: Color32 = Color32::from_rgb(43, 58, 72);
const WALL: Color32 = Color32::from_rgb(113, 137, 154);
const TRACK: Color32 = Color32::from_rgb(84, 232, 175);
const BARRIER: Color32 = Color32::from_rgb(209, 54, 53);
const CLOSED: u8 = 1 << 5;

struct Plate {
    image: TextureHandle,
    shape: [u32; 2],
    // Route directions use bits 0..4, solitary steps bit 4 and temporary closures bit 5.
    edges: Vec<u8>,
}

impl Plate {
    fn new(ctx: &Context, s: &Session, i: usize) -> Self {
        let map = s.doc.sheet(i).unwrap();
        let [w, h] = map.grid();
        let index = |[x, y]: [u32; 2]| (y * w + x) as usize;
        let mut edges = vec![0; (w * h) as usize];
        let field = s.coverage.as_ref().map(|r| &r.levels[i]);
        let max = s
            .coverage
            .as_ref()
            .and_then(|r| r.levels.iter().filter_map(|l| l.max_steps).max())
            .unwrap_or_default();
        if field.is_none()
            && let Ok(plan) = s.doc.plan()
        {
            for visit in plan.segments().filter(|v| v[0].0 == i) {
                edges[index(visit[0].1)] |= 16;
                for pair in visit.windows(2) {
                    let a = pair[0].1;
                    let b = pair[1].1;
                    let (p, q) = if a[0] < b[0] {
                        (1, 4)
                    } else if a[0] > b[0] {
                        (4, 1)
                    } else if a[1] < b[1] {
                        (2, 8)
                    } else {
                        (8, 2)
                    };
                    edges[index(a)] |= p;
                    edges[index(b)] |= q;
                }
            }
        }
        let mut colors = Vec::with_capacity(edges.len());
        for y in 0..h {
            for x in 0..w {
                let cell = [x, y];
                colors.push(match map.tile(cell) {
                    Some(Tile::Wall) => WALL,
                    Some(Tile::Floor) => match field {
                        Some(r) => super::reach::floor_color(r, max, cell),
                        None if edges[index(cell)] != 0 => Color32::from_rgb(33, 101, 85),
                        None => FLOOR,
                    },
                    _ => Color32::TRANSPARENT,
                });
            }
        }
        for at in s
            .obstacles()
            .iter()
            .filter(|a| a.level == s.world().levels[i].id)
        {
            edges[index(at.cell)] = CLOSED;
            colors[index(at.cell)] = BARRIER;
        }
        let image = ctx.load_texture(
            format!("level-{i}"),
            ColorImage::new([w as usize, h as usize], colors),
            TextureOptions::NEAREST,
        );
        Self {
            image,
            shape: [w, h],
            edges,
        }
    }

    fn paint(&self, p: &Painter, area: Rect) {
        p.image(
            self.image.id(),
            area,
            Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
            Color32::WHITE,
        );
    }
}

pub(super) struct Visit {
    pub floor: usize,
    pub first: [u32; 2],
    pub last: [u32; 2],
}

#[derive(Default)]
pub(super) struct Canvas {
    revision: Option<u64>,
    plates: Vec<Plate>,
    pub visits: Vec<Visit>,
    pub suspended: BTreeSet<usize>,
    views: BTreeMap<String, ([u32; 2], MapCamera2d)>,
    pub hovered: Option<[u32; 2]>,
    pub scale: f32,
    pub factor: f32,
    pub reset: bool,
    pub center: bool,
    #[cfg(test)]
    pub map_rect: Option<Rect>,
}

impl Canvas {
    pub fn sync(&mut self, ctx: &Context, s: &Session) {
        if self.revision == Some(s.revision) {
            return;
        }
        self.plates = (0..s.world().levels.len())
            .map(|i| Plate::new(ctx, s, i))
            .collect();
        self.views.retain(|name, (shape, _)| {
            s.world()
                .index(name)
                .is_ok_and(|i| self.plates[i].shape == *shape)
        });
        let blocked: BTreeSet<_> = s.obstacles().iter().map(|a| (&a.level, a.cell)).collect();
        self.suspended.clear();
        if !blocked.is_empty() {
            for (i, p) in s.world().portals.iter().enumerate() {
                if [&p.from, &p.to]
                    .iter()
                    .any(|a| blocked.contains(&(&a.level, a.cell)))
                {
                    self.suspended.insert(i);
                }
            }
        }
        self.visits.clear();
        if let Ok(plan) = s.doc.plan() {
            self.visits.extend(plan.segments().map(|visit| Visit {
                floor: visit[0].0,
                first: visit[0].1,
                last: visit[visit.len() - 1].1,
            }));
        }
        self.revision = Some(s.revision);
    }

    pub fn thumbnail(&self, ui: &Ui, index: usize, rect: Rect) {
        let Some(plate) = self.plates.get(index) else {
            return;
        };
        let [w, h] = plate.shape.map(|v| v as f32);
        let unit = (rect.width() / w).min(rect.height() / h);
        ui.painter().rect_filled(rect, 3, CANVAS);
        plate.paint(
            ui.painter(),
            Rect::from_center_size(rect.center(), vec2(w, h) * unit),
        );
    }

    pub fn draw(&mut self, ui: &mut Ui, s: &mut Session) -> Result<()> {
        self.sync(ui.ctx(), s);
        let (space, response) =
            ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let area = space.shrink2(vec2(17., 14.));
        if area.width() < 5. || area.height() < 5. {
            return Ok(());
        }
        let px = ui.ctx().pixels_per_point();
        let dims = (area.size() * px).round();
        let view = RenderViewport::new(0, 0, dims.x as u32, dims.y as u32).unwrap();
        let [w, h] = s.active().grid();
        let size = vec2(w as f32, h as f32);
        let (_, cam) = self.views.entry(s.id().to_owned()).or_insert_with(|| {
            let bounds = WorldBounds2d::new([0., 0.], [size.x, size.y]).unwrap();
            ([w, h], MapCamera2d::new(bounds, 0.93, 64.).unwrap())
        });
        if std::mem::take(&mut self.reset) {
            cam.reset();
        }
        if self.factor != 0. {
            cam.zoom_at(
                view,
                [f64::from(dims.x) * 0.5, f64::from(dims.y) * 0.5],
                self.factor,
            );
            self.factor = 0.;
        }
        let physical = |point: Pos2| {
            let d = (point - area.min) * px;
            [f64::from(d.x), f64::from(d.y)]
        };
        let pointer = response.hover_pos().filter(|p| area.contains(*p));
        if ui.is_enabled() {
            if let Some(pos) = pointer {
                let factor =
                    ui.input(|i| (i.smooth_scroll_delta().y * 0.0035).exp() * i.zoom_delta());
                if (factor - 1.).abs() > f32::EPSILON {
                    cam.zoom_at(view, physical(pos), factor);
                }
            }
            if response.dragged_by(PointerButton::Middle)
                || response.dragged_by(PointerButton::Primary)
            {
                let d = response.drag_delta() * px;
                cam.pan_by(view, [d.x, d.y]);
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            } else if pointer.is_some() {
                ui.ctx().set_cursor_icon(if s.tool == Tool::Select {
                    CursorIcon::PointingHand
                } else {
                    CursorIcon::Crosshair
                });
            }
            if response.secondary_clicked() {
                s.change_tool(Tool::Select);
            }
        }
        if std::mem::take(&mut self.center)
            && let Some([x, y]) = s.cursor
        {
            let cell_size = cam.camera(view).pixels_per_unit / px;
            cam.focus_at(
                view,
                [x as f32 + 0.5, y as f32 + 0.5],
                cam.zoom() * (15. / cell_size).max(1.),
            );
        }
        self.scale = cam.zoom();
        let camera = cam.camera(view);
        let unit = camera.pixels_per_unit / px;
        let origin =
            area.min + dims / (px * 2.) - vec2(camera.position[0], camera.position[1]) * unit;
        let rect = Rect::from_min_size(origin, size * unit);
        #[cfg(test)]
        {
            self.map_rect = Some(rect);
        }
        self.hovered = pointer
            .and_then(|pos| cam.world_at(view, physical(pos)))
            .map(|p| p.map(|v| v.floor() as u32));
        let p = ui.painter_at(space);
        backdrop(&p, space);
        let p = ui.painter_at(area);
        self.plates[s.floor].paint(&p, rect);
        let field = Field { p: &p, rect, unit };
        field.detail(s, &self.plates[s.floor]);
        field.markers(s, &self.suspended);
        if let Some(cell) = self.hovered
            && !is_goal(s, cell)
        {
            field.select(cell, if s.active().walkable(cell) { GOLD } else { BAD });
        }
        if ui.is_enabled()
            && response.clicked()
            && let Some(cell) = self.hovered
        {
            response.request_focus();
            if s.tool == Tool::Reach && ui.input(|i| i.modifiers.shift) {
                s.toggle_obstacle(cell)?;
            } else {
                s.click(cell)?;
            }
        }
        Ok(())
    }
}

fn is_goal(s: &Session, cell: [u32; 2]) -> bool {
    s.coverage
        .as_ref()
        .is_some_and(|r| r.goal.level == s.id() && r.goal.cell == cell)
}

fn backdrop(p: &Painter, rect: Rect) {
    p.rect_filled(rect, 0, CANVAS);
    let st = Stroke::new(1., Color32::from_rgb(26, 32, 39));
    let mut x = rect.left();
    while x < rect.right() {
        p.vline(x, rect.y_range(), st);
        x += 32.;
    }
    let mut y = rect.top();
    while y < rect.bottom() {
        p.hline(rect.x_range(), y, st);
        y += 32.;
    }
}

struct Field<'a> {
    p: &'a Painter,
    rect: Rect,
    unit: f32,
}
impl Field<'_> {
    fn point(&self, [x, y]: [u32; 2]) -> Pos2 {
        self.rect.min + vec2(x as f32 + 0.5, y as f32 + 0.5) * self.unit
    }

    fn detail(&self, s: &Session, layer: &Plate) {
        let u = self.unit;
        let p = self.p;
        p.rect_stroke(self.rect, 0, Stroke::new(1., DIM), StrokeKind::Outside);
        if u < 6. {
            return;
        }
        let visible = p.clip_rect().intersect(self.rect);
        let [w, h] = layer.shape;
        let first = (visible.min - self.rect.min) / u;
        let end = (visible.max - self.rect.min) / u;
        let low_x = (first.x as u32).saturating_sub(1);
        let high_x = ((end.x.ceil() as u32) + 1).min(w);
        let low_y = (first.y as u32).saturating_sub(1);
        let high_y = ((end.y.ceil() as u32) + 1).min(h);
        for y in low_y..high_y {
            for x in low_x..high_x {
                let pos = self.point([x, y]);
                let cell = Rect::from_center_size(pos, Vec2::splat(u));
                let wall = match s.active().tile([x, y]) {
                    Some(Tile::Wall) => true,
                    Some(Tile::Floor) => false,
                    _ => continue,
                };
                p.rect_stroke(
                    cell,
                    0,
                    Stroke::new(1., Color32::from_black_alpha(92)),
                    StrokeKind::Inside,
                );
                if wall && u >= 10. {
                    let thick = (u * 0.10).clamp(1.0, 4.);
                    let edge = cell.shrink(1.5);
                    p.hline(
                        edge.x_range(),
                        edge.top() + thick / 2.,
                        Stroke::new(thick, Color32::from_rgb(157, 181, 196)),
                    );
                    p.hline(
                        edge.x_range(),
                        edge.bottom() - thick / 2.,
                        Stroke::new(thick, Color32::from_rgb(73, 95, 111)),
                    );
                }
                if let Some(report) = &s.coverage {
                    if layer.edges[(y * w + x) as usize] == CLOSED {
                        let stripe = cell.shrink2(vec2(u * 0.18, u * 0.41));
                        p.rect_filled(stripe, 1, Color32::WHITE);
                    } else if !wall && report.levels[s.floor].distance([x, y]).is_none() {
                        let box_rect = cell.shrink(u * 0.23);
                        p.line_segment(
                            [box_rect.left_bottom(), box_rect.right_top()],
                            Stroke::new((u * 0.06).clamp(1., 3.), Color32::from_rgb(248, 156, 135)),
                        );
                    }
                    continue;
                }
                let bits = layer.edges[(y * w + x) as usize];
                if bits != 0 {
                    let r = (u * 0.09).clamp(1., 4.);
                    for (bit, delta) in [(1, Vec2::X), (2, Vec2::Y), (4, -Vec2::X), (8, -Vec2::Y)] {
                        if bits & bit != 0 {
                            p.line_segment(
                                [pos, pos + delta * (u * 0.5 + 0.5)],
                                Stroke::new(r * 2., TRACK),
                            );
                        }
                    }
                    p.circle_filled(pos, r, TRACK);
                }
            }
        }
    }

    fn select(&self, cell: [u32; 2], color: Color32) {
        let r = Rect::from_center_size(self.point(cell), Vec2::splat(self.unit.max(7.)));
        self.p
            .rect_stroke(r, 2, Stroke::new(2., color), StrokeKind::Inside);
    }

    fn pin(&self, cell: [u32; 2], label: &str, color: Color32, selected: bool) {
        let p = self.p;
        let point = self.point(cell);
        let r = (self.unit * 0.44).clamp(2.5, 15.);
        if !p.clip_rect().expand(20.).contains(point) {
            return;
        }
        if selected {
            p.circle_stroke(point, r + 3., Stroke::new(2., GOLD));
        }
        p.circle_filled(point, r + 1.5, CANVAS);
        p.circle_filled(point, r, color);
        if r >= 7. {
            let size = (r * 1.35)
                .min(15.)
                .min(2.6 * r / label.chars().count() as f32);
            p.text(point, Align2::CENTER_CENTER, label, title(size), CANVAS);
        }
    }

    fn markers(&self, s: &Session, suspended: &BTreeSet<usize>) {
        let on_floor = |a: &Address| a.level == s.id();
        if s.coverage.is_none()
            && let Some(trip) = &s.world().route
        {
            for (at, label) in [(&trip.start, "А"), (&trip.goal, "Б")] {
                if on_floor(at) && s.active().tile(at.cell).is_some() {
                    self.pin(
                        at.cell,
                        label,
                        if s.doc.plan().is_ok() { TRACK } else { BAD },
                        false,
                    );
                }
            }
        }
        // At a shared arrival give the selected link the last paint.
        for highlight in [false, true] {
            for (i, p) in s.world().portals.iter().enumerate() {
                if (s.selected == Some(i)) != highlight || suspended.contains(&i) {
                    continue;
                }
                let at = if on_floor(&p.from) {
                    &p.from
                } else if on_floor(&p.to) {
                    &p.to
                } else {
                    continue;
                };
                let color = if p.two_way { BLUE } else { VIOLET };
                if s.active().tile(at.cell).is_some() {
                    let ink = if s.active().walkable(at.cell) {
                        color
                    } else {
                        BAD
                    };
                    self.pin(at.cell, &(i + 1).to_string(), ink, highlight);
                }
            }
        }
        if let Some(r) = &s.coverage
            && on_floor(&r.goal)
        {
            self.pin(r.goal.cell, "Ц", GOLD, true);
        }
        if let Some(cell) = s.cursor
            && !is_goal(s, cell)
            && s.active().tile(cell).is_some()
        {
            self.select(cell, GOLD);
        }
        if let Some(start) = &s.start
            && on_floor(start)
        {
            self.pin(start.cell, "А", GOLD, true);
        }
    }
}
