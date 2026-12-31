use super::*;
use crate::features::edits::RoutePreview;
use mapkit::RouteStatus;

#[derive(Default)]
pub(super) struct Overlay {
    lines: Vec<[Pos2; 2]>,
    pins: Vec<(Pos2, &'static str, bool)>,
    occupied: Vec<Rect>,
    width: f32,
    radius: f32,
}

impl Overlay {
    pub fn new(ed: &Editor, area: Rect, step: f32, rect: &impl Fn(Cell) -> Rect) -> Self {
        if ed.tool != Tool::Route {
            return Self::default();
        }
        let width = (step * 0.19).clamp(1.5, 6.);
        let radius = (step * 0.41).clamp(2.5, 15.);
        let mut result = Self {
            width,
            radius,
            ..Self::default()
        };
        let mut pin = |cell, text, open| {
            let center = rect(cell).center();
            if area.expand(radius + 2.).contains(center) {
                result.pins.push((center, text, open));
                result.occupied.push(Rect::from_center_size(
                    center,
                    Vec2::splat(2. * radius + 4.),
                ));
            }
        };
        match &ed.route {
            RoutePreview::Start(c) => pin(*c, "A", ed.map().walkable(*c)),
            RoutePreview::Complete(route) => {
                if route.start != route.goal {
                    pin(route.start, "A", ed.map().walkable(route.start));
                }
                pin(route.goal, "B", route.status == RouteStatus::Found);
                // Combine straight runs before clipping and testing label placement.
                let turns = route
                    .path
                    .windows(3)
                    .filter_map(|w| (w[0].x != w[2].x && w[0].y != w[2].y).then_some(w[1]));
                let mut from = rect(route.start).center();
                for cell in turns.chain(route.path.last().copied()) {
                    let to = rect(cell).center();
                    let bounds = Rect::from_two_pos(from, to).expand(width * 0.5 + 2.);
                    if from != to && area.intersects(bounds) {
                        result.lines.push([from, to]);
                        result.occupied.push(bounds);
                    }
                    from = to;
                }
            }
            _ => {}
        }
        result
    }

    pub fn label_pos(&self, at: Pos2, radius: f32, size: Vec2) -> Option<Pos2> {
        let inset = if self.pins.is_empty() {
            radius + 2.
        } else {
            self.radius + 5.
        };
        let x = at.x - size.x * 0.5;
        [pos2(x, at.y + inset), pos2(x, at.y - inset - size.y)]
            .into_iter()
            .find(|pos| {
                let bounds = Rect::from_min_size(*pos, size).expand2(vec2(5., 2.));
                !self.occupied.iter().any(|r| r.intersects(bounds))
            })
    }

    pub fn paint(&self, p: &Painter) {
        for stroke in [
            Stroke::new(self.width + 2., CANVAS),
            Stroke::new(self.width, GREEN),
        ] {
            for edge in &self.lines {
                p.line_segment(*edge, stroke);
            }
        }
        for &(center, text, open) in &self.pins {
            let color = if open { GREEN } else { BAD };
            p.circle(center, self.radius, color, Stroke::new(1.7, CANVAS));
            if self.radius >= 7. {
                p.text(
                    center,
                    Align2::CENTER_CENTER,
                    text,
                    title((self.radius * 1.3).min(16.)),
                    CANVAS,
                );
            }
        }
    }
}
