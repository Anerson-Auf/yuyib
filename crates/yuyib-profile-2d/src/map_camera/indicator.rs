use super::{MapCamera2d, MapEdgeIndicator2d, RenderViewport, SpriteRenderError};

impl MapCamera2d {
    /// Locate an arrow pointing at an off-screen world target without moving the camera.
    ///
    /// Returns `Ok(None)` for a target anywhere in the full physical viewport,
    /// including the padding. Left and top are visible, right and bottom exclusive.
    /// For an off-screen target, the ray from the centre of the padded rectangle
    /// to the projected target meets its edge at the arrow's anchor. Padding is
    /// `[left, top, right, bottom]` in physical pixels, as in [`Self::frame_points`].
    ///
    /// The position includes the viewport origin, ready for pointer hit testing.
    /// At zero padding the anchor stays just inside the exclusive edges.
    /// Direction is a screen-space unit vector with Y increasing downwards.
    ///
    /// # Errors
    ///
    /// Rejects non-finite or out-of-map targets (far edges excluded) and
    /// invalid projections. Padding must be finite and non-negative and leave
    /// a positive area, even when the target is visible.
    ///
    /// ```
    /// use yuyib_profile_2d::{MapCamera2d, WorldBounds2d};
    /// use yuyib_render::RenderViewport;
    ///
    /// let view = RenderViewport::new(40, 20, 400, 200).unwrap();
    /// let bounds = WorldBounds2d::new([0.0; 2], [400.0, 200.0]).unwrap();
    /// let mut map = MapCamera2d::new(bounds, 1.0, 8.0).unwrap();
    /// map.focus_at(view, [200.0, 100.0], 4.0);
    /// let arrow = map.edge_indicator(view, [280.0, 100.0], [12.0; 4]).unwrap().unwrap();
    /// let [x, y] = arrow.position; // Absolute physical pixels.
    /// assert_eq!(view.local_position(x, y), Some([388.0, 100.0]));
    /// assert!(arrow.direction[0] > 0.0);
    /// ```
    pub fn edge_indicator(
        self,
        view: RenderViewport,
        target: [f32; 2],
        padding: [f32; 4],
    ) -> Result<Option<MapEdgeIndicator2d>, SpriteRenderError> {
        let size = [view.width(), view.height()];
        let pixels = size.map(f64::from);
        let [start, end] = super::padded_area(pixels, padding)?;
        if !self.contains(target) {
            return Err(SpriteRenderError::InvalidCamera(
                "indicator target outside map",
            ));
        }

        let point = self
            .camera(view)
            .world_to_screen(target, size)?
            .map(f64::from);
        if !point.iter().all(|v| v.is_finite()) {
            return Err(SpriteRenderError::InvalidCamera(
                "invalid indicator projection",
            ));
        }
        if (0..2).all(|i| (0.0..pixels[i]).contains(&point[i])) {
            return Ok(None);
        }

        // The target lies outside a positive-area rectangle. At least one
        // component spans a full half-extent, even for an axis-aligned ray.
        let half = [(end[0] - start[0]) * 0.5, (end[1] - start[1]) * 0.5];
        let center = [start[0] + half[0], start[1] + half[1]];
        let delta = [point[0] - center[0], point[1] - center[1]];
        let scale = (delta[0].abs() / half[0]).max(delta[1].abs() / half[1]);
        let length = delta[0].hypot(delta[1]);
        let origin = [view.x(), view.y()].map(f64::from);
        let position = std::array::from_fn(|i| {
            let local = (center[i] + delta[i] / scale).clamp(start[i], end[i]);
            // Apply the exclusive edge after translation: adding a large
            // origin can round a local coordinate back onto the far edge.
            (origin[i] + local).min((origin[i] + pixels[i]).next_down())
        });
        Ok(Some(MapEdgeIndicator2d {
            position,
            direction: delta.map(|v| v / length),
        }))
    }
}

#[cfg(test)]
mod tests;
