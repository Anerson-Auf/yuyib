//! Board units to viewport-local pixels. The caller owns the viewport origin.
//! Invalid updates leave the view intact. Unrepresentable points map to the origin.

use super::layout::CARD;
use std::array::from_fn;

#[cfg(test)]
#[path = "camera/tests.rs"]
mod tests;

const MIN_ZOOM: f64 = 0.05;
const MAX_ZOOM: f64 = 2.25;

#[derive(Debug, Clone, Copy)]
pub(super) struct Camera {
    pub(super) zoom: f64,
    offset: [f64; 2],
    minimum: f64,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            zoom: 1.,
            offset: [0.; 2],
            minimum: MIN_ZOOM,
        }
    }
}

fn finite(point: [f64; 2]) -> bool {
    point.into_iter().all(f64::is_finite)
}

fn viewport(size: [f64; 2]) -> bool {
    finite(size) && size[0] > 0. && size[1] > 0.
}

fn point_or_origin(point: [f64; 2]) -> [f64; 2] {
    if finite(point) { point } else { [0.; 2] }
}

impl Camera {
    // Commit both axes together. A long graph can fit below the normal wheel
    // limit, so allow zooming all the way back out to that overview.
    fn set_view(&mut self, zoom: f64, offset: [f64; 2], minimum: f64) {
        if zoom.is_normal() && zoom > 0. && finite(offset) {
            self.zoom = zoom;
            self.offset = offset;
            self.minimum = minimum.min(zoom);
        }
    }

    pub(super) fn fit(&mut self, at: &[[f64; 2]], size: [f64; 2]) {
        if at.is_empty() || !viewport(size) {
            return;
        }
        let mut lo = at[0];
        let mut hi = at[0];
        for &point in at {
            if !finite(point) {
                return;
            }
            for i in 0..2 {
                lo[i] = lo[i].min(point[i]);
                hi[i] = hi[i].max(point[i]);
            }
        }
        let span: [f64; 2] = from_fn(|i| hi[i] - lo[i] + CARD[i]);
        let mut zoom = 1.1_f64;
        for i in 0..2 {
            let margin = 24_f64.min(size[i] * 0.1);
            zoom = zoom.min((size[i] - 2. * margin) / span[i]);
        }
        let offset = from_fn(|i| (size[i] - span[i] * zoom) / 2. - lo[i] * zoom);
        self.set_view(zoom, offset, MIN_ZOOM);
    }

    pub(super) fn project(&self, point: [f64; 2]) -> [f64; 2] {
        point_or_origin(from_fn(|i| point[i] * self.zoom + self.offset[i]))
    }

    pub(super) fn world(&self, point: [f64; 2]) -> [f64; 2] {
        point_or_origin(from_fn(|i| (point[i] - self.offset[i]) / self.zoom))
    }

    pub(super) fn pan(&mut self, delta: [f64; 2]) {
        let offset = from_fn(|i| self.offset[i] + delta[i]);
        self.set_view(self.zoom, offset, self.minimum);
    }

    pub(super) fn zoom_at(&mut self, anchor: [f64; 2], factor: f64) {
        if !factor.is_finite() || factor <= 0. || !finite(anchor) {
            return;
        }
        let zoom = (self.zoom * factor).clamp(self.minimum, MAX_ZOOM);
        let change = (zoom - self.zoom) / self.zoom;
        let offset = from_fn(|i| self.offset[i] + (self.offset[i] - anchor[i]) * change);
        self.set_view(zoom, offset, self.minimum);
    }

    pub(super) fn reveal(&mut self, at: [f64; 2], size: [f64; 2]) {
        if !viewport(size) || !finite(at) {
            return;
        }
        let readable = if self.zoom < 0.65 { 1. } else { self.zoom };
        let zoom = readable.min(size[0] / CARD[0]).min(size[1] / CARD[1]);
        // Keep the card centre fixed while scaling, then move only the axes
        // on which the card would be clipped.
        let offset = from_fn(|i| {
            let centre = at[i] + CARD[i] / 2.;
            let desired = self.offset[i] + centre * (self.zoom - zoom);
            let first = -at[i] * zoom;
            let slack = (size[i] - CARD[i] * zoom).max(0.);
            desired.clamp(first, first + slack)
        });
        self.set_view(zoom, offset, self.minimum);
    }
}
