//! Pointer navigation for maps in physical sub-viewports.

use crate::WorldBounds2d;
use yuyib_render::RenderViewport;
use yuyib_render_2d::{Camera2d, SpriteRenderError};

mod framing;
mod indicator;

/// Arrow anchor and orientation for an off-screen map target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapEdgeIndicator2d {
    /// Absolute physical pixels in the same space as [`MapCamera2d::world_at`].
    /// Use [`RenderViewport::local_position`] for viewport-local drawing.
    pub position: [f64; 2],
    /// Unit vector towards the target in screen space, positive right and down.
    pub direction: [f64; 2],
}

fn padded_area(pixels: [f64; 2], padding: [f32; 4]) -> Result<[[f64; 2]; 2], SpriteRenderError> {
    let [left, top, right, bottom] = padding.map(f64::from);
    let start = [left, top];
    let end = [pixels[0] - right, pixels[1] - bottom];
    if padding.iter().any(|v| !v.is_finite() || *v < 0.0)
        || start[0] >= end[0]
        || start[1] >= end[1]
    {
        return Err(SpriteRenderError::InvalidCamera("invalid frame padding"));
    }
    Ok([start, end])
}

/// Fit a bounded map, zoom about the pointer and drag the map in screen pixels.
///
/// Keep one of these per view. Pass the same physical viewport to input and
/// drawing. Resizing re-evaluates the fit without accumulating scale changes.
/// Coordinates outside a map or its view do not pick a world position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapCamera2d {
    bounds: WorldBounds2d,
    size: [f32; 2],
    center: [f32; 2],
    fill: f32,
    zoom: f32,
    max_zoom: f32,
}

impl MapCamera2d {
    /// At zoom 1, the limiting dimension occupies `fill` of the viewport.
    /// Use 1 for an edge-to-edge fit or 0.92 for a 4% gutter on either side.
    ///
    /// # Errors
    ///
    /// Requires positive area, `0 < fill <= 1` and a finite zoom limit of
    /// at least one. Rejects scales outside the finite camera range.
    #[allow(clippy::cast_precision_loss)]
    pub fn new(bounds: WorldBounds2d, fill: f32, max_zoom: f32) -> Result<Self, SpriteRenderError> {
        let min = bounds.min();
        let max = bounds.max();
        let size = [max[0] - min[0], max[1] - min[1]];
        if !(size.iter().all(|v| v.is_finite() && *v > 0.0)
            && fill > 0.0
            && fill <= 1.0
            && max_zoom.is_finite()
            && max_zoom >= 1.0)
        {
            return Err(SpriteRenderError::InvalidCamera(
                "invalid map bounds, fit or zoom limit",
            ));
        }
        // Verify both the widest visible world and the largest projection
        // coefficient over non-empty physical viewport sizes.
        let longest = size[0].max(size[1]);
        let pixels = u32::MAX as f32;
        let extent = min.into_iter().chain(max).map(f32::abs).fold(1.0, f32::max);
        if !(pixels / (fill / longest)).is_finite()
            || !(pixels / longest * fill * max_zoom * 2.0 * extent).is_finite()
        {
            return Err(SpriteRenderError::InvalidCamera(
                "map scale exceeds camera precision",
            ));
        }
        let center = [min[0] + size[0] * 0.5, min[1] + size[1] * 0.5];
        Ok(Self {
            bounds,
            size,
            center,
            fill,
            zoom: 1.0,
            max_zoom,
        })
    }

    /// The current multiple of the fit scale.
    #[must_use]
    pub const fn zoom(self) -> f32 {
        self.zoom
    }

    /// Show the whole map again.
    pub fn reset(&mut self) {
        let min = self.bounds.min();
        self.center = [min[0] + self.size[0] * 0.5, min[1] + self.size[1] * 0.5];
        self.zoom = 1.0;
    }

    /// Resolve the draw camera. Axes shorter than the view stay centred.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn camera(self, view: RenderViewport) -> Camera2d {
        let w = view.width() as f32;
        let h = view.height() as f32;
        let scale = (w / self.size[0]).min(h / self.size[1]) * self.fill * self.zoom;
        let half = [w * 0.5 / scale, h * 0.5 / scale];
        Camera2d::new(self.bounds.clamp_camera_center(self.center, half), scale)
    }

    /// Pick the map under a global physical pointer. The far edges are exclusive.
    #[must_use]
    pub fn world_at(self, view: RenderViewport, cursor: [f64; 2]) -> Option<[f32; 2]> {
        let point = self.unproject(view, cursor)?;
        self.contains(point).then_some(point)
    }

    fn contains(self, point: [f32; 2]) -> bool {
        let min = self.bounds.min();
        let max = self.bounds.max();
        (min[0]..max[0]).contains(&point[0]) && (min[1]..max[1]).contains(&point[1])
    }

    #[allow(clippy::cast_possible_truncation)]
    fn unproject(self, view: RenderViewport, [x, y]: [f64; 2]) -> Option<[f32; 2]> {
        let local = view.local_position(x, y)?;
        self.camera(view)
            .screen_to_world(local.map(|v| v as f32), [view.width(), view.height()])
            .ok()
    }

    /// Centre a point of interest at the requested multiple of the fit scale.
    /// The map stays within its pan limits. As with [`Self::world_at`], the far
    /// edges are exclusive. Invalid targets and non-positive zooms have no effect.
    /// Returns whether the camera changed.
    pub fn focus_at(&mut self, view: RenderViewport, point: [f32; 2], zoom: f32) -> bool {
        if !zoom.is_finite() || zoom <= 0.0 || !self.contains(point) {
            return false;
        }
        let mut next = *self;
        next.center = point;
        next.zoom = zoom.clamp(1.0, self.max_zoom);
        next.center = next.camera(view).position;
        if next == *self {
            return false;
        }
        *self = next;
        true
    }

    /// Multiply zoom around a global physical pointer, keeping its world
    /// position fixed where bounds permit. Returns whether to request a frame.
    /// Invalid factors and pointers outside the viewport have no effect.
    #[allow(clippy::float_cmp)] // Exact equality avoids spurious frames at a hard limit.
    pub fn zoom_at(&mut self, view: RenderViewport, cursor: [f64; 2], factor: f32) -> bool {
        if !factor.is_finite() || factor <= 0.0 {
            return false;
        }
        let next = (self.zoom * factor).clamp(1.0, self.max_zoom);
        if next == self.zoom {
            return false;
        }
        let Some(point) = self.unproject(view, cursor) else {
            return false;
        };
        let camera = self.camera(view);
        let ratio = self.zoom / next;
        self.zoom = next;
        self.center = std::array::from_fn(|i| point[i] + (camera.position[i] - point[i]) * ratio);
        self.center = self.camera(view).position;
        true
    }

    /// Drag the map by a delta in physical pixels, positive right and down.
    /// Non-finite deltas and pushes against the edge do not request redraws.
    #[allow(clippy::float_cmp)] // Report a change only if the resulting f32 position differs.
    pub fn pan_by(&mut self, view: RenderViewport, delta: [f32; 2]) -> bool {
        if !delta.iter().all(|v| v.is_finite()) {
            return false;
        }
        let camera = self.camera(view);
        let mut next = *self;
        next.center =
            std::array::from_fn(|i| camera.position[i] - delta[i] / camera.pixels_per_unit);
        let center = next.camera(view).position;
        if center == camera.position {
            return false;
        }
        self.center = center;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn navigation(fill: f32) -> MapCamera2d {
        let map = WorldBounds2d::new([-70.0, -50.0], [130.0, 50.0]).unwrap();
        MapCamera2d::new(map, fill, 16.0).unwrap()
    }

    fn close(a: [f32; 2], b: [f32; 2]) {
        assert!(
            a.into_iter().zip(b).all(|(x, y)| (x - y).abs() < 0.0001),
            "{a:?} {b:?}"
        );
    }

    #[test]
    fn world_focus_survives_resize_and_rejects_outside_targets() {
        let view = RenderViewport::new(27, 16, 502, 251).unwrap();
        let mut nav = navigation(1.0);
        let point = [52.0, -27.0];
        assert!(nav.focus_at(view, point, 4.0));
        assert!(!nav.focus_at(view, point, 4.0));
        close(nav.camera(view).position, point);
        let resized = RenderViewport::new(15, 20, 600, 400).unwrap();
        close(nav.world_at(resized, [315.0, 220.0]).unwrap(), point);
        let before = nav;
        for target in [[130.0, 0.0], [1.0, 50.0], [1.0, -51.0], [f32::NAN, 1.0]] {
            assert!(!nav.focus_at(view, target, 6.0));
        }
        for zoom in [-1.0, 0.0, f32::NAN, f32::INFINITY] {
            assert!(!nav.focus_at(view, point, zoom));
        }
        assert_eq!(nav, before);
        assert!(nav.focus_at(view, [-70.0, -50.0], 24.0));
        close(nav.camera(view).position, [-63.75, -46.875]);
        assert!((nav.zoom() - 16.0).abs() < f32::EPSILON);
        assert!(nav.focus_at(view, point, 0.5));
        assert_eq!(nav, navigation(1.0));
    }

    #[test]
    fn negative_origin_zoom_and_drag_keep_the_same_tile_under_the_cursor() {
        let mut nav = navigation(1.0);
        let view = RenderViewport::new(37, 19, 400, 200).unwrap();
        let pointer = [297.0, 89.0];
        let anchor = nav.world_at(view, pointer).unwrap();
        close(anchor, [60.0, -15.0]);
        assert!(nav.zoom_at(view, pointer, 2.0));
        close(nav.world_at(view, pointer).unwrap(), anchor);
        assert!(nav.pan_by(view, [-32.0, 24.0]));
        close(nav.world_at(view, [265.0, 113.0]).unwrap(), anchor);
        close(nav.camera(view).position, [53.0, -13.5]);
        nav.reset();
        assert_eq!(nav, navigation(1.0));
    }

    #[test]
    fn letterbox_and_viewport_edges_are_not_tiles() {
        let mut nav = navigation(1.0);
        let square = RenderViewport::new(7, 11, 400, 400).unwrap();
        for cursor in [[6.0, 111.0], [7.0, 110.0], [407.0, 111.0], [7.0, 311.0]] {
            assert!(nav.world_at(square, cursor).is_none());
        }
        close(nav.world_at(square, [7.0, 111.0]).unwrap(), [-70.0, -50.0]);
        assert!(!nav.pan_by(square, [10.0, -20.0]));
        assert!(nav.zoom_at(square, [407.0 - 0.5, 37.5], 2.0));
        close(nav.camera(square).position, [79.875, 0.0]);
        let tall = RenderViewport::new(0, 0, 101, 1903).unwrap();
        close(nav.camera(tall).position, [79.875, 0.0]);
        let wide = RenderViewport::new(0, 0, 1903, 101).unwrap();
        close(nav.camera(wide).position, [30.0, 0.0]);
        assert!(!nav.pan_by(wide, [10.0, 0.0]));
        close(nav.camera(square).position, [79.875, 0.0]);
    }

    #[test]
    fn input_limits_cancel_non_finite_samples_and_stop_redrawing_at_the_edges() {
        let mut nav = navigation(0.92);
        let view = RenderViewport::new(1, 1, 800, 400).unwrap();
        let pointer = [401.0, 201.0];
        let original = nav;
        for factor in [f32::NAN, f32::INFINITY, -1.0, 0.0, 0.7, 1.0] {
            assert!(!nav.zoom_at(view, pointer, factor));
        }
        for p in [
            [0.0, 80.0],
            [801.0, 20.0],
            [f64::NAN, 1.0],
            [1.0, f64::INFINITY],
        ] {
            assert!(!nav.zoom_at(view, p, 2.0));
        }
        assert!(!nav.pan_by(view, [f32::INFINITY, 4.0]));
        assert_eq!(nav, original);
        assert!(nav.zoom_at(view, pointer, f32::MAX));
        assert!((nav.zoom() - 16.0).abs() <= f32::EPSILON);
        assert!(!nav.zoom_at(view, pointer, 1.1));
        assert!(nav.pan_by(view, [f32::MAX, -f32::MAX]));
        assert!(!nav.pan_by(view, [1.0, -1.0]));
        let (origin, size) = nav.camera(view).viewport([800, 400]).unwrap();
        close([origin[0], origin[1] + size[1]], [-70.0, 50.0]);
        assert!(nav.zoom_at(view, pointer, f32::MIN_POSITIVE));
        assert_eq!(nav, original);
    }

    #[test]
    fn accepts_one_pixel_and_fractional_dpi_without_scale_drift() {
        let mut nav = navigation(0.92);
        for view in [
            RenderViewport::new(6, 9, 1, 1).unwrap(),
            RenderViewport::from_logical(12.5, 8.0, 501.0, 289.0, 1.25, [900, 600]).unwrap(),
        ] {
            let at = [
                f64::from(view.x()) + f64::from(view.width()) * 0.5,
                f64::from(view.y()) + f64::from(view.height()) * 0.5,
            ];
            let camera = nav.camera(view);
            for _ in 0..64 {
                assert!(nav.zoom_at(view, at, 1.25));
                assert!(nav.zoom_at(view, at, 0.8));
            }
            close(nav.world_at(view, at).unwrap(), [30.0, 0.0]);
            assert_eq!(nav.camera(view), camera);
        }
    }

    #[test]
    fn rejects_empty_bounds_and_unrepresentable_scales() {
        let map = navigation(1.0).bounds;
        for (fill, max) in [
            (0.0, 1.0),
            (1.1, 8.0),
            (f32::NAN, 1.0),
            (1.0, 0.9),
            (1.0, f32::INFINITY),
            (1.0, f32::MAX),
            (f32::MIN_POSITIVE, 8.0),
        ] {
            assert!(MapCamera2d::new(map, fill, max).is_err());
        }
        for end in [
            [0.0, 9.0],
            [5.0, 0.0],
            [f32::MAX, 300.0],
            [f32::MIN_POSITIVE; 2],
        ] {
            let bounds = WorldBounds2d::new([0.0; 2], end).unwrap();
            assert!(MapCamera2d::new(bounds, 1.0, 1.0).is_err());
        }
    }
}
