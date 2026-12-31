use super::{MapCamera2d, RenderViewport, SpriteRenderError};

impl MapCamera2d {
    /// Frame world points in a physical viewport, with pixel padding in
    /// `[left, top, right, bottom]` order. Include the actor's current position
    /// as well as the centres of the cells still to enter.
    ///
    /// Reads the points once without allocating. The tightest framing is
    /// limited by the map's zoom and pan bounds. A single point can use the
    /// maximum zoom. Short map axes stay centred, as in [`Self::camera`].
    ///
    /// `Ok(true)` means the projected points fit the padded rectangle. At zero
    /// padding the viewport's right and bottom edges remain exclusive. This
    /// reports fit even if the camera was already there.
    /// `Ok(false)` relaxes padding when a map edge, minimum zoom or camera
    /// precision prevents a full fit. It keeps the closest overview that
    /// shows the points, falling back to the whole map at zoom 1.
    ///
    /// # Errors
    ///
    /// Leaves the camera unchanged on empty input, a non-finite or out-of-map
    /// point (far edges excluded as in [`Self::focus_at`]), or non-finite,
    /// negative padding or padding that leaves no positive area.
    ///
    /// ```
    /// use yuyib_profile_2d::{MapCamera2d, WorldBounds2d};
    /// use yuyib_render::RenderViewport;
    ///
    /// let view = RenderViewport::new(40, 20, 800, 400).unwrap();
    /// let map = WorldBounds2d::new([0.0; 2], [100.0, 50.0]).unwrap();
    /// let mut camera = MapCamera2d::new(map, 1.0, 8.0).unwrap();
    /// let hero = [30.25, 20.5];
    /// let path = [[31.5, 20.5], [31.5, 21.5]];
    /// let points = std::iter::once(hero).chain(path);
    /// assert!(camera.frame_points(view, points, [24.0, 48.0, 24.0, 16.0]).unwrap());
    /// ```
    pub fn frame_points(
        &mut self,
        view: RenderViewport,
        points: impl IntoIterator<Item = [f32; 2]>,
        padding: [f32; 4],
    ) -> Result<bool, SpriteRenderError> {
        let frame = Frame::new(*self, view, points, padding)?;
        let mut overview = *self;
        overview.reset();
        let base = f64::from(overview.camera(view).pixels_per_unit);
        let mut scale = frame.scale_limit(base * f64::from(self.max_zoom));
        let mut best = overview;

        // Budget one span fit, two tighter limits from the map edges (one
        // per axis) and two corrections for f32 rounding.
        for _ in 0..5 {
            let mut next = overview;
            frame.place(&mut next, view, scale / base);
            let (overflow, visible) = frame.measure(next, view)?;
            if visible && overflow <= 0.0 {
                *self = next;
                return Ok(true);
            }
            if visible && next.zoom > best.zoom {
                best = next;
            }
            if next.zoom <= 1.0 {
                break;
            }
            let limit = frame.limit_at_edges(overview, scale);
            scale = if limit < scale {
                limit
            } else {
                // Allow for the measured error on both sides. Step down by
                // at least one representable zoom, even at an exclusive edge.
                let corrected = f64::from(next.zoom) / (1.0 + 2.0 * overflow);
                base * corrected.min(f64::from(next.zoom.next_down()))
            };
        }

        *self = best;
        Ok(false)
    }
}

struct Frame {
    min: [f32; 2],
    max: [f32; 2],
    pixels: [f64; 2],
    start: [f64; 2],
    end: [f64; 2],
}

impl Frame {
    fn new(
        map: MapCamera2d,
        view: RenderViewport,
        points: impl IntoIterator<Item = [f32; 2]>,
        padding: [f32; 4],
    ) -> Result<Self, SpriteRenderError> {
        let pixels = [view.width(), view.height()].map(f64::from);
        let [left, top, right, bottom] = padding.map(f64::from);
        let start = [left, top];
        let end = [pixels[0] - right, pixels[1] - bottom];
        if padding.iter().any(|v| !v.is_finite() || *v < 0.0)
            || start[0] >= end[0]
            || start[1] >= end[1]
        {
            return Err(SpriteRenderError::InvalidCamera("invalid frame padding"));
        }
        let mut min = map.bounds.max();
        let mut max = map.bounds.min();
        for point in points {
            if !map.contains(point) {
                return Err(SpriteRenderError::InvalidCamera("frame point outside map"));
            }
            for (i, value) in point.into_iter().enumerate() {
                min[i] = min[i].min(value);
                max[i] = max[i].max(value);
            }
        }
        if min[0] > max[0] {
            return Err(SpriteRenderError::InvalidCamera("empty frame"));
        }
        Ok(Self {
            min,
            max,
            pixels,
            start,
            end,
        })
    }

    fn scale_limit(&self, mut scale: f64) -> f64 {
        for i in 0..2 {
            let span = f64::from(self.max[i]) - f64::from(self.min[i]);
            if span > 0.0 {
                scale = scale.min((self.end[i] - self.start[i]) / span);
            }
        }
        scale
    }

    fn limit_at_edges(&self, map: MapCamera2d, mut scale: f64) -> f64 {
        // While an axis can pan, zooming out only shrinks the gap between a
        // point and a map edge. If that gap is too small, only a centred map
        // with gutters can help. A tighter limit on Y can also constrain X.
        for i in 0..2 {
            let min = f64::from(self.min[i]);
            let max = f64::from(self.max[i]);
            let mid = f64::from(map.center[i]);
            let half = self.pixels[i] * 0.5;
            if min < mid && (min - f64::from(map.bounds.min()[i])) * scale < self.start[i] {
                scale = scale.min((half - self.start[i]) / (mid - min));
            }
            let far_gap = (f64::from(map.bounds.max()[i]) - max) * scale;
            if max > mid && far_gap < self.pixels[i] - self.end[i] {
                scale = scale.min((self.end[i] - half) / (max - mid));
            }
        }
        scale
    }

    #[allow(clippy::cast_possible_truncation)] // Narrow only the final camera parameters.
    fn place(&self, map: &mut MapCamera2d, view: RenderViewport, zoom: f64) {
        map.zoom = zoom.clamp(1.0, f64::from(map.max_zoom)) as f32;
        let scale = f64::from(map.camera(view).pixels_per_unit);
        map.center = std::array::from_fn(|i| {
            let offset = (self.pixels[i] - self.start[i] - self.end[i]) / scale;
            ((f64::from(self.min[i]) + f64::from(self.max[i]) + offset) * 0.5) as f32
        });
        map.center = map.camera(view).position;
    }

    fn measure(
        &self,
        map: MapCamera2d,
        view: RenderViewport,
    ) -> Result<(f64, bool), SpriteRenderError> {
        let camera = map.camera(view);
        let size = [view.width(), view.height()];
        let min = camera.world_to_screen(self.min, size)?.map(f64::from);
        let max = camera.world_to_screen(self.max, size)?.map(f64::from);
        let mut overflow = 0.0_f64;
        let mut visible = true;
        for i in 0..2 {
            visible &= min[i] >= 0.0 && max[i] < self.pixels[i];
            let error = (self.start[i] - min[i]).max(max[i] - self.end[i]);
            overflow = overflow.max(error / (self.end[i] - self.start[i]));
        }
        Ok((overflow, visible))
    }
}

#[cfg(test)]
mod tests;
