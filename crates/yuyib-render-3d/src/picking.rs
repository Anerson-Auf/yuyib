//! Physical viewport picking for perspective cameras and affine box proxies.
use super::{Camera3d, MeshRenderError, all_finite, inverse_transpose_3x3};
use yuyib_render::RenderViewport;

/// A world-space half-line starting at the eye. Camera methods return a unit direction.
/// The half-line extends beyond both camera clip planes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewportRay3d {
    /// Camera position in world units.
    pub origin: [f32; 3],
    /// World-space direction of travel.
    pub direction: [f32; 3],
}

impl Camera3d {
    /// Cast a ray from a global physical pointer. The right and bottom edges
    /// belong to the next view. A pointer outside this view returns `None`.
    ///
    /// # Errors
    ///
    /// Returns [`MeshRenderError::InvalidCamera`] for an invalid camera or direction.
    pub fn viewport_ray(
        self,
        view: RenderViewport,
        [x, y]: [f64; 2],
    ) -> Result<Option<ViewportRay3d>, MeshRenderError> {
        let Some([x, y]) = view.local_position(x, y) else {
            return Ok(None);
        };
        self.ray_from_ndc(
            [view.width(), view.height()],
            [
                2.0 * x / f64::from(view.width()) - 1.0,
                1.0 - 2.0 * y / f64::from(view.height()),
            ],
        )
        .map(Some)
    }

    /// Build a ray through normalized device coordinates. The upper left is
    /// `[-1, 1]`. Values beyond the view are allowed for captured drags.
    ///
    /// # Errors
    ///
    /// Returns [`MeshRenderError::InvalidCamera`] for an invalid camera or direction.
    #[allow(clippy::cast_possible_truncation)] // The normalized direction fits in f32.
    pub fn ray_from_ndc(
        self,
        size: [u32; 2],
        [x, y]: [f64; 2],
    ) -> Result<ViewportRay3d, MeshRenderError> {
        let matrix = self.view_projection(size)?;
        // The perspective matrix stores scaled right and up in rows 0 and 1,
        // and unit forward in row 3. Undo the focal scales without inverting
        // depth, which loses precision when far is much larger than near.
        let row = |r: usize| [matrix[r], matrix[4 + r], matrix[8 + r]].map(f64::from);
        let right = row(0);
        let up = row(1);
        let forward = row(3);
        let dx = x / dot(right, right);
        let dy = y / dot(up, up);
        let direction = std::array::from_fn(|i| forward[i] + right[i] * dx + up[i] * dy);
        let length = dot(direction, direction).sqrt();
        if !length.is_finite() || length == 0.0 {
            return Err(MeshRenderError::InvalidCamera("invalid pick ray"));
        }
        Ok(ViewportRay3d {
            origin: self.position,
            direction: direction.map(|v| (v / length) as f32),
        })
    }

    /// Project a point into global physical pixels. Non-finite points, points
    /// outside the clip planes and points outside the half-open view return
    /// `None`. This does not test occlusion.
    ///
    /// # Errors
    ///
    /// Returns [`MeshRenderError::InvalidCamera`] if the camera is invalid.
    pub fn world_to_viewport(
        self,
        view: RenderViewport,
        point: [f32; 3],
    ) -> Result<Option<[f64; 2]>, MeshRenderError> {
        let m = self
            .view_projection([view.width(), view.height()])?
            .map(f64::from);
        let p = point.map(f64::from);
        let component = |row: usize| dot([m[row], m[row + 4], m[row + 8]], p) + m[row + 12];
        let depth = component(3);
        if !(f64::from(self.near)..=f64::from(self.far)).contains(&depth) {
            return Ok(None);
        }
        let x = f64::from(view.x()) + (1.0 + component(0) / depth) * f64::from(view.width()) * 0.5;
        let y = f64::from(view.y()) + (1.0 - component(1) / depth) * f64::from(view.height()) * 0.5;
        Ok(view.local_position(x, y).map(|_| [x, y]))
    }
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl ViewportRay3d {
    /// First forward intersection with an axis-aligned local box centred at
    /// zero, transformed by a column-major affine matrix. Distances are in
    /// world units. From inside the box the hit is the exit face.
    ///
    /// Rejects invalid rays, non-positive extents and singular or ill-conditioned
    /// transforms using the same precision test as lit rendering.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)] // Check the returned f32 distance.
    pub fn hit_box(self, model: [f32; 16], half_extents: [f32; 3]) -> Option<f32> {
        if !all_finite(&self.origin)
            || !all_finite(&model)
            || [model[3], model[7], model[11], model[15]] != [0.0, 0.0, 0.0, 1.0]
            || !half_extents.iter().all(|v| v.is_finite() && *v > 0.0)
        {
            return None;
        }
        let inverse_rows = inverse_transpose_3x3(model)?.map(f64::from);
        let offset = std::array::from_fn(|i| f64::from(self.origin[i]) - f64::from(model[12 + i]));
        let dir = self.direction.map(f64::from);
        let length = dot(dir, dir).sqrt();
        if !length.is_finite() || length == 0.0 {
            return None;
        }
        // Normalize only in world space. A local normalization changes t
        // differently for every scaled instance and breaks nearest-hit order.
        let direction = dir.map(|x| x / length);
        let mut enter = f64::NEG_INFINITY;
        let mut exit = f64::INFINITY;
        for (row, half) in inverse_rows
            .as_chunks::<4>()
            .0
            .iter()
            .zip(half_extents.map(f64::from))
        {
            let axis = [row[0], row[1], row[2]];
            let origin = dot(axis, offset);
            let slope = dot(axis, direction);
            if slope == 0.0 {
                if origin.abs() > half {
                    return None;
                }
                continue;
            }
            let a = (-half - origin) / slope;
            let b = (half - origin) / slope;
            enter = enter.max(a.min(b));
            exit = exit.min(a.max(b));
            if exit < enter || exit < 0.0 {
                return None;
            }
        }
        let hit = (if enter >= 0.0 { enter } else { exit }) as f32;
        hit.is_finite().then_some(hit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yuyib_game_3d::Transform3d;

    #[test]
    fn offset_view_pick_round_trips_even_with_roll_and_a_large_depth_ratio() {
        let view = RenderViewport::new(613, 95, 763, 415).unwrap();
        let camera = Camera3d::new(
            [11.0, 7.0, -4.0],
            [1.0, -1.0, 2.0],
            [0.2, 1.0, -0.5],
            0.83,
            0.0001,
            200_000.0,
        );
        for y in [95.5, 151.7, 302.5, 509.5] {
            for x in [613.5, 970.0, 994.5, 1375.5] {
                let ray = camera.viewport_ray(view, [x, y]).unwrap().unwrap();
                assert_eq!(ray.origin, camera.position);
                let d = ray.direction.map(f64::from);
                assert!((dot(d, d) - 1.0).abs() < 1e-6);
                let point = std::array::from_fn(|i| ray.origin[i] + 7.5 * ray.direction[i]);
                let [px, py] = camera.world_to_viewport(view, point).unwrap().unwrap();
                assert!(
                    (px - x).abs() < 0.001 && (py - y).abs() < 0.001,
                    "{px} {py} != {x} {y}"
                );
            }
        }
        let [x, y] = camera
            .world_to_viewport(view, camera.target)
            .unwrap()
            .unwrap();
        assert!((x - 994.5).abs() < 0.001 && (y - 302.5).abs() < 0.001);
    }

    #[test]
    fn picking_respects_shared_edges_and_clipping() {
        let view = RenderViewport::new(100, 20, 200, 200).unwrap();
        let camera = Camera3d::new(
            [0.0; 3],
            [0.0, 0.0, -1.0],
            [0.0, 1.0, 0.0],
            std::f32::consts::FRAC_PI_2,
            1.0,
            9.0,
        );
        let corner = camera.viewport_ray(view, [100.0, 20.0]).unwrap().unwrap();
        assert!(
            corner.direction[0] < 0.0 && corner.direction[1] > 0.0 && corner.direction[2] < 0.0
        );
        for at in [
            [300.0, 20.0],
            [100.0, 220.0],
            [99.9, 100.0],
            [101.0, 19.5],
            [f64::NAN, 120.0],
        ] {
            assert_eq!(camera.viewport_ray(view, at).unwrap(), None);
        }
        for z in [-9.0, -5.0, -1.0] {
            assert_eq!(
                camera.world_to_viewport(view, [0.0, 0.0, z]).unwrap(),
                Some([200.0, 120.0])
            );
        }
        for z in [-9.01, -0.9, 0.0, 2.0, f32::NAN, f32::INFINITY] {
            assert_eq!(camera.world_to_viewport(view, [0.0, 0.0, z]).unwrap(), None);
        }
        assert_eq!(
            camera.world_to_viewport(view, [-2.0, 2.0, -2.0]).unwrap(),
            Some([100.0, 20.0])
        );
        for at in [[2.0, 0.0, -2.0], [0.0, -2.0, -2.0]] {
            assert_eq!(camera.world_to_viewport(view, at).unwrap(), None);
        }
        assert!(camera.ray_from_ndc([12, 23], [f64::INFINITY, 0.0]).is_err());
        assert!(camera.ray_from_ndc([0, 23], [0.0, 0.0]).is_err());
        assert!(
            Camera3d {
                up: [0.0; 3],
                ..camera
            }
            .viewport_ray(view, [110.0, 23.0])
            .is_err()
        );
    }

    #[test]
    fn transformed_box_keeps_world_distance_for_shear_scale_and_reflection() {
        let ray = ViewportRay3d {
            origin: [5.0, 2.0, 10.0],
            direction: [0.0, 0.0, -1.0],
        };
        let matrix = [
            0.0, 4.0, 0.0, 0.0, 1.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.25, 0.0, 4.0, 0.0, 2.0, 1.0,
        ];
        let half = [0.6, 1.2, 0.5];
        assert_eq!(ray.hit_box(matrix, half), Some(7.875));
        let miss = ViewportRay3d {
            origin: [5.0, -2.0, 10.0],
            ..ray
        };
        assert_eq!(miss.hit_box(matrix, half), None);
        let inside = ViewportRay3d {
            origin: [4.0, 0.0, 2.0],
            direction: [0.0, 0.0, -2.0],
        };
        assert_eq!(inside.hit_box(matrix, half), Some(0.125));
        let back = ViewportRay3d {
            direction: [0.0, 0.0, 1.0],
            ..ray
        };
        assert_eq!(back.hit_box(matrix, half), None);
    }

    #[test]
    fn transformed_box_rejects_bad_inputs_and_handles_long_thin_draws() {
        let matrix = Transform3d::IDENTITY
            .with_scale([128.0, 0.004, 0.027])
            .column_major();
        let ray = ViewportRay3d {
            origin: [5.0, 2.0, 0.0],
            direction: [0.0, -1.0, 0.0],
        };
        let half = [0.5; 3];
        let hit = ray.hit_box(matrix, half).unwrap();
        assert!((hit - 1.998).abs() < 1e-6);
        for v in [0.0, f32::NAN, f32::INFINITY] {
            let invalid = ViewportRay3d {
                direction: [v; 3],
                ..ray
            };
            assert_eq!(invalid.hit_box(matrix, half), None);
            assert_eq!(ray.hit_box(matrix, [v; 3]), None);
        }
        for (i, v) in [(0, 0.0), (7, 0.1), (12, f32::NAN), (15, 0.0)] {
            let mut invalid = matrix;
            invalid[i] = v;
            assert_eq!(ray.hit_box(invalid, half), None);
        }
    }
}
