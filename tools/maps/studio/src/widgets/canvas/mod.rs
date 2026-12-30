use crate::{
    features::edits::{Editor, Plane, Tool},
    shared::ui::*,
};
use eframe::egui::*;
use mapkit::{Atlas, Cell, Layer, Map};
use std::collections::{BTreeMap, BTreeSet};

mod route;

#[cfg(test)]
mod tests;

pub struct Sheet {
    source: Atlas,
    texture: TextureHandle,
}
impl Sheet {
    pub fn from_atlas(ctx: &Context, source: &Atlas) -> Self {
        let image = ColorImage::from_rgba_unmultiplied([64, 32], source.pixels());
        let texture = ctx.load_texture("sheet", image, TextureOptions::NEAREST);
        Self {
            source: source.clone(),
            texture,
        }
    }
    pub fn sync(&mut self, ctx: &Context, source: &Atlas) {
        if source != &self.source {
            *self = Self::from_atlas(ctx, source)
        }
    }
    pub fn id(&self) -> TextureId {
        self.texture.id()
    }
}

const RULER: f32 = 22.;
pub struct View {
    pub grid: bool,
    pub labels: bool,
    pub links: bool,
    pub hover: Option<Cell>,
    pub scale: f32,
    offset: Vec2,
    fit: bool,
    panning: bool,
}
impl Default for View {
    fn default() -> Self {
        Self {
            grid: true,
            labels: true,
            links: true,
            hover: None,
            scale: 1.,
            offset: Vec2::ZERO,
            fit: true,
            panning: false,
        }
    }
}
impl View {
    pub fn fit(&mut self) {
        self.fit = true;
    }
    pub fn zoom(&mut self, factor: f32) {
        self.zoom_at(factor, Vec2::ZERO);
    }
    fn zoom_at(&mut self, factor: f32, anchor: Vec2) {
        let after = (self.scale * factor).clamp(0.0625, 5.);
        self.offset = anchor - (anchor - self.offset) * after / self.scale;
        self.scale = after;
        self.fit = false;
    }
    pub fn focus(&mut self, map: &Map, c: Cell) {
        self.fit = false;
        self.scale = self.scale.max(1.);
        self.offset = (size(map) * 0.5 - vec2(c.x as f32 + 0.5, c.y as f32 + 0.5)) * self.step();
    }
    fn step(&self) -> f32 {
        32. * self.scale
    }
    fn origin(&self, area: Rect, map: &Map) -> Pos2 {
        let p = area.center() + self.offset - size(map) * (self.step() * 0.5);
        pos2(p.x.round(), p.y.round())
    }
    pub fn prepare(&mut self, available: Vec2, map: &Map) {
        if self.fit {
            let avail = available - Vec2::splat(RULER + 60.);
            let s = size(map);
            self.scale = (avail.x / s.x).min(avail.y / s.y).floor().clamp(2., 64.) / 32.;
            self.offset = Vec2::ZERO;
        }
    }
    fn layout(&mut self, area: Rect, map: &Map) {
        self.prepare(area.size() + Vec2::splat(RULER), map);
        let limit = (area.size() + size(map) * self.step()) * 0.5 - vec2(26., 26.);
        self.offset = self
            .offset
            .clamp(-limit.max(Vec2::ZERO), limit.max(Vec2::ZERO));
    }
    fn locate(&self, area: Rect, map: &Map, pos: Pos2) -> Option<Cell> {
        let local = (pos - self.origin(area, map)) / self.step();
        if !area.contains(pos) || local.x < 0. || local.y < 0. {
            return None;
        }
        let c = Cell::new(local.x as u32, local.y as u32);
        map.contains(c).then_some(c)
    }
    pub fn show(
        &mut self,
        ui: &mut Ui,
        ed: &mut Editor,
        texture: TextureId,
        enabled: bool,
    ) -> mapkit::Result<()> {
        let (outer, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let area = Rect::from_min_max(outer.min + vec2(RULER, RULER), outer.max);
        self.layout(area, ed.map());
        let mut outcome = Ok(());
        self.hover = None;
        if enabled {
            let (pos, delta, primary, secondary, middle, pressed, down, scroll, pinch, pan) = ui
                .input(|i| {
                    let p = &i.pointer;
                    (
                        p.interact_pos(),
                        p.delta(),
                        p.primary_pressed(),
                        p.secondary_pressed(),
                        p.button_pressed(PointerButton::Middle),
                        p.any_pressed(),
                        p.any_down(),
                        i.smooth_scroll_delta().y,
                        i.zoom_delta(),
                        i.key_down(Key::Space),
                    )
                });
            if let Some(pos) = pos {
                if resp.contains_pointer() && area.contains(pos) {
                    if (scroll != 0. || pinch != 1.) && !ed.drawing() {
                        self.zoom_at((scroll * 0.0035).exp() * pinch, pos - area.center());
                        self.layout(area, ed.map());
                    }
                    self.hover = self.locate(area, ed.map(), pos);
                    if ed.pasting()
                        && !self.panning
                        && !pan
                        && delta != Vec2::ZERO
                        && let Some(cell) = self.hover
                    {
                        ed.preview_at(cell);
                    }
                    if pressed && (middle || primary && (ed.tool == Tool::Pan || pan)) {
                        self.panning = true;
                        self.fit = false;
                        ed.finish();
                    } else if (primary || secondary) && !self.panning {
                        if let Some(c) = self.hover {
                            outcome = ed.begin(c, secondary)
                        } else if ed.tool == Tool::Select {
                            ed.selected = None
                        }
                    }
                    let cursor = if self.panning {
                        CursorIcon::Grabbing
                    } else if pan || ed.tool == Tool::Pan {
                        CursorIcon::Grab
                    } else if ed.tool == Tool::Select {
                        CursorIcon::Default
                    } else {
                        CursorIcon::Crosshair
                    };
                    ui.ctx().set_cursor_icon(cursor);
                }
                if self.panning && down && !pressed {
                    self.offset += delta;
                    self.layout(area, ed.map())
                }
                if ed.drawing()
                    && let Some(c) = self.locate(area, ed.map(), pos)
                {
                    ed.drag(c)
                }
            }
            if !down {
                self.panning = false;
                if ed.drawing() {
                    ed.finish()
                }
            }
        } else {
            self.panning = false
        }
        self.paint(ui, outer, area, ed, texture);
        outcome
    }
    fn paint(&self, ui: &Ui, outer: Rect, area: Rect, ed: &Editor, texture: TextureId) {
        let m = ed.map();
        let p = ui.painter().with_clip_rect(area);
        let step = self.step();
        let origin = self.origin(area, m);
        let bounds = Rect::from_min_size(origin, size(m) * step);
        p.rect_filled(area, 0, CANVAS);
        let faint = Color32::from_rgb(25, 30, 37);
        let mut x = origin.x - (origin.x - area.left()).div_euclid(48.) * 48.;
        while x < area.right() {
            p.vline(x, area.y_range(), Stroke::new(1., faint));
            x += 48.;
        }
        let mut y = origin.y - (origin.y - area.top()).div_euclid(48.) * 48.;
        while y < area.bottom() {
            p.hline(area.x_range(), y, Stroke::new(1., faint));
            y += 48.;
        }
        p.rect_filled(
            bounds.translate(vec2(0., 6.)).expand(4.),
            3,
            Color32::from_black_alpha(64),
        );
        p.rect_filled(bounds, 0, INPUT);
        let first = ((area.left_top() - origin) / step).floor().max(Vec2::ZERO);
        let end = (((area.right_bottom() - origin) / step).ceil() + Vec2::splat(1.)).min(size(m));
        let to_rect = |c: Cell| {
            let pt = origin + vec2(c.x as f32, c.y as f32) * step;
            Rect::from_min_max(pt, pt + Vec2::splat(step))
        };
        let mut mesh = Mesh::with_texture(texture);
        let uv = [
            Rect::from_min_max(pos2(0., 0.), pos2(0.5, 1.)),
            Rect::from_min_max(pos2(0.5, 0.), pos2(1., 1.)),
        ];
        for y in first.y as u32..end.y as u32 {
            for x in first.x as u32..end.x as u32 {
                let c = Cell::new(x, y);
                let cell = to_rect(c);
                for (idx, layer) in [Layer::Floor, Layer::Walls].into_iter().enumerate() {
                    if ed.visible[idx]
                        && let Some(gid @ 1..=2) =
                            ed.preview_tile(layer, c).or_else(|| m.tile(layer, c))
                    {
                        mesh.add_rect_with_uv(cell, uv[(gid - 1) as usize], Color32::WHITE);
                    }
                }
            }
        }
        p.add(Shape::mesh(mesh));
        if self.grid && step >= 8. {
            for ix in first.x as u32..=end.x as u32 {
                p.vline(origin.x + ix as f32 * step, bounds.y_range(), gridline(ix));
            }
            for iy in first.y as u32..=end.y as u32 {
                p.hline(bounds.x_range(), origin.y + iy as f32 * step, gridline(iy));
            }
        }
        p.rect_stroke(
            bounds.expand(1.),
            0,
            Stroke::new(1., Color32::from_rgb(102, 118, 136)),
            StrokeKind::Inside,
        );
        let overlay = route::Overlay::new(ed, area, step, &to_rect);
        if ed.visible[2] {
            if self.links {
                let mut names = BTreeMap::new();
                for mark in m.markers() {
                    names
                        .entry(mark.name.as_str())
                        .and_modify(|v| *v = None)
                        .or_insert(Some(mark));
                }
                let mut pairs = BTreeSet::new();
                for mark in m.markers() {
                    for (key, value) in &mark.fields {
                        if key.starts_with("ref_")
                            && let Some(Some(target)) = names.get(value.as_str())
                            && target.cell != mark.cell
                            && pairs.insert((mark.id, target.id))
                        {
                            let a = to_rect(mark.cell).center();
                            let b = to_rect(target.cell).center();
                            if !Rect::from_two_pos(a, b).intersects(area) {
                                continue;
                            }
                            let dir = (b - a).normalized();
                            let focused =
                                ed.selected == Some(mark.id) || ed.selected == Some(target.id);
                            let stroke = Stroke::new(
                                1.6,
                                if focused {
                                    GREEN
                                } else {
                                    GOLD.gamma_multiply(0.72)
                                },
                            );
                            // Keep long, off-screen or dense links from expanding into thousands of dash shapes.
                            if pairs.len() <= 96
                                && (a - b).length() < area.width().max(area.height()) * 1.5
                            {
                                p.add(Shape::dashed_line(&[a, b], stroke, 6., 5.));
                            } else {
                                p.line_segment([a, b], stroke);
                            }
                            if area.contains(b) && (a - b).length() > 32. {
                                p.arrow(b - dir * 24., dir * 9., stroke);
                            }
                        }
                    }
                }
            }
            for mark in m.markers() {
                let cell = to_rect(mark.cell);
                if !area.expand(90.).intersects(cell) {
                    continue;
                }
                let at = cell.center();
                let selected = ed.selected == Some(mark.id);
                let fg = if selected { GREEN } else { GOLD };
                let radius = (step * 0.32).clamp(2., 15.);
                let diamond = vec![
                    at + vec2(0., -radius),
                    at + vec2(radius, 0.),
                    at + vec2(0., radius),
                    at - vec2(radius, 0.),
                ];
                p.add(Shape::convex_polygon(diamond, fg, Stroke::new(1.7, CANVAS)));
                p.rect_filled(
                    Rect::from_center_size(at, Vec2::splat((radius * 0.5).max(1.))),
                    1,
                    CANVAS,
                );
                if selected {
                    p.rect_stroke(cell, 3, Stroke::new(2., GREEN), StrokeKind::Inside);
                }
                if self.labels && step >= 18. {
                    let galley = p.layout_no_wrap(short(&mark.name, 18), mono(12.), TEXT);
                    let Some(pos) = overlay.label_pos(at, radius, galley.size()) else {
                        continue;
                    };
                    let r = Rect::from_min_size(pos, galley.size()).expand2(vec2(5., 2.));
                    p.rect_filled(r, 3, Color32::from_black_alpha(182));
                    p.galley(pos, galley, fg);
                }
            }
        }
        let mut seen = BTreeSet::new();
        for issue in &ed.issues {
            if let Some(c) = issue.cell
                && c.x >= first.x as u32
                && c.y >= first.y as u32
                && c.x < end.x as u32
                && c.y < end.y as u32
                && seen.insert(c)
            {
                let cell = to_rect(c);
                let col = if issue.severity == mapkit::Severity::Error {
                    BAD
                } else {
                    GOLD
                };
                p.rect_filled(cell, 0, col.gamma_multiply(0.24));
                p.rect_stroke(cell, 0, Stroke::new(1.5, col), StrokeKind::Inside);
            }
        }
        overlay.paint(&p);
        if let Some(region) = ed.region() {
            let r = Rect::from_min_size(
                to_rect(region.start).min,
                vec2(region.width as f32, region.height as f32) * step,
            );
            let color = if !ed.pasting() {
                GOLD
            } else if ed.fits_paste() {
                GREEN
            } else {
                BAD
            };
            p.rect_filled(r, 0, color.gamma_multiply(0.13));
            p.rect_stroke(r, 0, Stroke::new(2., color), StrokeKind::Inside);
            let label = format!(
                "{} × {}   ({}, {})",
                region.width, region.height, region.start.x, region.start.y
            );
            let galley = p.layout_no_wrap(label, mono(13.), CANVAS);
            let size = galley.size() + vec2(12., 6.);
            let mut pos = r.left_top() - vec2(0., size.y);
            if pos.y < area.top() {
                pos.y = r.bottom();
            }
            if r.intersects(area) {
                pos = pos.clamp(area.min, (area.max - size).max(area.min));
                p.rect_filled(Rect::from_min_size(pos, size), 3, color);
                p.galley(pos + vec2(6., 3.), galley, CANVAS);
            }
        }
        if let Some(c) = self.hover
            && !self.panning
            && !ed.pasting()
        {
            let r = to_rect(c);
            let fg = if ed.tool == Tool::Route {
                if m.walkable(c) { GREEN } else { BAD }
            } else if ed.tool == Tool::Erase {
                BAD
            } else if ed.plane == Plane::Points {
                GOLD
            } else {
                GREEN
            };
            p.rect_filled(r, 0, fg.gamma_multiply(0.12));
            p.rect_stroke(r, 0, Stroke::new(1.8, fg), StrokeKind::Inside);
        }
        let full = ui.painter();
        let top = Rect::from_min_max(outer.min, pos2(outer.right(), area.top()));
        let left = Rect::from_min_max(
            pos2(outer.left(), area.top()),
            pos2(area.left(), outer.bottom()),
        );
        full.rect_filled(top, 0, BAR);
        full.rect_filled(left, 0, BAR);
        full.hline(outer.x_range(), area.top(), Stroke::new(1., LINE));
        full.vline(area.left(), outer.y_range(), Stroke::new(1., LINE));
        let stride = if step >= 33. {
            1
        } else if step >= 16. {
            2
        } else if step >= 8. {
            4
        } else if step >= 4. {
            8
        } else {
            16
        };
        for x in first.x as u32..end.x as u32 {
            let px = origin.x + (x as f32 + 0.5) * step;
            if px >= area.left() + 5.
                && px < area.right()
                && (x % stride == 0 || self.hover.is_some_and(|c| c.x == x))
            {
                full.text(
                    pos2(px, top.center().y),
                    Align2::CENTER_CENTER,
                    x.to_string(),
                    mono(11.),
                    if self.hover.is_some_and(|c| c.x == x) {
                        GOLD
                    } else {
                        DIM
                    },
                );
            }
        }
        for y in first.y as u32..end.y as u32 {
            let py = origin.y + (y as f32 + 0.5) * step;
            if py >= area.top() + 6.
                && py < area.bottom()
                && (y % stride == 0 || self.hover.is_some_and(|c| c.y == y))
            {
                full.text(
                    pos2(left.center().x, py),
                    Align2::CENTER_CENTER,
                    y.to_string(),
                    mono(11.),
                    if self.hover.is_some_and(|c| c.y == y) {
                        GOLD
                    } else {
                        DIM
                    },
                );
            }
        }
    }
}
fn size(m: &Map) -> Vec2 {
    vec2(m.width() as f32, m.height() as f32)
}
fn gridline(n: u32) -> Stroke {
    Stroke::new(
        1.,
        Color32::from_white_alpha(if n.is_multiple_of(5) { 29 } else { 12 }),
    )
}
