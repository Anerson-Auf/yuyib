//! Canvas-local minimap. Only the viewport outline follows the camera.

use super::{camera::Camera, layout::CARD};
use std::array::from_fn;

#[cfg(test)]
#[path = "atlas/tests.rs"]
mod tests;

const LONG_GRAPH: usize = 16;
const INSET: f64 = 12.;
const PADDING: f64 = 9.;

type Point = [f64; 2];
type Rect = [f64; 4];

pub(super) struct Atlas {
    pub(super) bounds: Rect,
    pub(super) cards: Vec<Rect>,
    pub(super) window: Option<Rect>,
    lo: Point,
    hi: Point,
    origin: Point,
    scale: f64,
}

impl Atlas {
    pub(super) fn new(at: &[Point], cam: &Camera, size: Point) -> Option<Self> {
        if size[0] < 480.
            || size[1] < 320.
            || !size.into_iter().all(f64::is_finite)
            || !cam.zoom.is_finite()
            || cam.zoom <= 0.
        {
            return None;
        }
        let mut lo = *at.first()?;
        let mut hi = lo;
        for &point in at {
            if !point.into_iter().all(f64::is_finite) {
                return None;
            }
            for i in 0..2 {
                lo[i] = lo[i].min(point[i]);
                hi[i] = hi[i].max(point[i] + CARD[i]);
            }
        }
        let start = cam.world([0.; 2]);
        let end = cam.world(size);
        if at.len() < LONG_GRAPH && (0..2).all(|i| start[i] <= lo[i] && end[i] >= hi[i]) {
            return None;
        }

        let w = (size[0] * 0.2).round().clamp(150., 180.);
        let h = (w * 0.64).round();
        let bounds = [size[0] - w - INSET, size[1] - h - INSET, w, h];
        let span: Point = from_fn(|i| hi[i] - lo[i]);
        if !span.into_iter().all(|s| s.is_finite() && s > 0.) {
            return None;
        }
        let scale = ((w - 2. * PADDING) / span[0]).min((h - 2. * PADDING) / span[1]);
        let origin: Point = from_fn(|i| bounds[i] + (bounds[i + 2] - span[i] * scale) / 2.);

        // Enlarge subpixel marks about their true centres. Leave a pixel
        // around the smallest card for the viewport outline on long chains.
        let project = |p: Point, extent: Point, minimum: f64| {
            let [width, height] = extent.map(|side| (side * scale).max(minimum));
            let centre = |i: usize| origin[i] + (p[i] - lo[i] + extent[i] / 2.) * scale;
            [
                centre(0) - width / 2.,
                centre(1) - height / 2.,
                width,
                height,
            ]
        };
        let cards = at.iter().map(|&p| project(p, CARD, 2.)).collect();
        let corner: Point = from_fn(|i| start[i].max(lo[i]));
        let visible: Point = from_fn(|i| end[i].min(hi[i]) - corner[i]);
        let window = visible
            .into_iter()
            .all(|side| side > 0.)
            .then(|| project(corner, visible, 4.));
        Some(Self {
            bounds,
            cards,
            window,
            lo,
            hi,
            origin,
            scale,
        })
    }

    /// Clicks in the letterbox margins stop at the nearest edge of the graph.
    pub(super) fn world(&self, local: Point) -> Option<Point> {
        let inside = (0..2).all(|i| {
            let start = self.bounds[i];
            (start..start + self.bounds[i + 2]).contains(&local[i])
        });
        inside.then(|| {
            from_fn(|i| {
                (self.lo[i] + (local[i] - self.origin[i]) / self.scale)
                    .clamp(self.lo[i], self.hi[i])
            })
        })
    }
}
