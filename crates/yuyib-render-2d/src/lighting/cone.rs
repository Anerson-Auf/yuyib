use super::LightingError2d;

/// Angular falloff for a [`PointLight2d`](crate::PointLight2d). Both half-angles
/// are measured from the axis in radians with `0 <= inner <= outer <= π`.
/// The centre retains its radial intensity. Equal half-angles give an inclusive
/// hard edge with a small angular allowance for floating-point rounding.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightCone2d {
    /// Clockwise world-space angle in radians from +X, with +Y pointing down.
    pub direction_radians: f32,
    /// Half-angle in radians up to which the radial contribution is unchanged.
    pub inner_half_angle: f32,
    /// Half-angle in radians at which the soft transition reaches zero.
    pub outer_half_angle: f32,
}

impl LightCone2d {
    /// Creates a cone. Inputs are validated together with the original lights.
    #[must_use]
    pub const fn new(direction_radians: f32, inner_half_angle: f32, outer_half_angle: f32) -> Self {
        Self {
            direction_radians,
            inner_half_angle,
            outer_half_angle,
        }
    }

    pub(super) fn validate(cones: &[Option<Self>], lights: usize) -> Result<(), LightingError2d> {
        if cones.len() != lights {
            return Err(LightingError2d::InvalidLight(cones.len().min(lights)));
        }
        for (index, cone) in cones.iter().enumerate() {
            if let Some(cone) = cone
                && (!cone.direction_radians.is_finite()
                    || !(0.0..=std::f32::consts::PI).contains(&cone.outer_half_angle)
                    || !(0.0..=cone.outer_half_angle).contains(&cone.inner_half_angle))
            {
                return Err(LightingError2d::InvalidLight(index));
            }
        }
        Ok(())
    }

    pub(super) fn packed(self) -> [f32; 4] {
        // The orthographic camera translates and scales both axes equally.
        let (y, x) = self.direction_radians.sin_cos();
        if self.inner_half_angle < self.outer_half_angle {
            // Keep the original soft falloff even if both cosines round alike.
            return [
                x,
                y,
                self.outer_half_angle.cos(),
                self.inner_half_angle.cos(),
            ];
        }

        // A fixed cosine tolerance widens a zero-width beam by O(sqrt(epsilon)).
        // Instead rotate the closed edge by atan(t) <= 4 * EPSILON radians
        // to cover rounding the axis, ray and two dot products. Keep at least
        // half of a narrow rear gap. f32::consts::PI rounds above π.
        let (sin, cos) = self.outer_half_angle.sin_cos();
        let sin = sin.max(0.0);
        let mut t = 4.0 * f32::EPSILON;
        if cos < 0.0 {
            t = t.min(0.5 * sin);
        }
        // Twice the rotated (cos, sin) pair always has a component outside
        // [-1, 1], tagging hard edges without an extra uniform or a lost bit.
        [x, y, 2.0 * (cos - t * sin), 2.0 * (sin + t * cos)]
    }
}

// Inward half-plane normals in the same light-local coordinates as the
// shader's segment test. Compute them once per visible directional light.
pub(super) struct ShadowSector {
    normals: [[f64; 2]; 3],
}

impl ShadowSector {
    // Both WGSL dot products, length and division round in f32. Only the
    // conservative wall query gets this larger cosine-space tolerance.
    const GUARD: f32 = 32.0 * f32::EPSILON;

    pub(super) fn new(packed: [f32; 4]) -> Option<Self> {
        let [x, y, edge_z, edge_w] = packed.map(f64::from);
        // Decode the guarded edge used by angular_weight. GUARD also covers
        // rounding of the two unit vectors and the tiny scale from rotation.
        let outer = if edge_z.abs().max(edge_w.abs()) > 1.0 {
            edge_z * 0.5
        } else {
            edge_z
        };
        let c = outer - f64::from(Self::GUARD);
        // A sector wider than a half-plane is not convex. Keep the circular
        // query for it and for any degenerate boundary calculation.
        let s2 = x * x + y * y - c * c;
        if c <= 0.0 || s2 <= 0.0 || !s2.is_finite() {
            return None;
        }
        // For axis a and ray p, a·p >= c|p| implies a·p >= 0 and
        // sqrt(|a|² - c²) (a·p) >= c |perp(a)·p|. Use the actual packed
        // axis length so a rounded sin/cos pair need not be exactly unit.
        let s = s2.sqrt();
        Some(Self {
            normals: [
                [x, y],
                [s * x - c * y, s * y + c * x],
                [s * x + c * y, s * y - c * x],
            ],
        })
    }

    pub(super) fn intersects(&self, bounds: [f32; 4]) -> bool {
        let [left, top, right, bottom] = bounds.map(f64::from);
        // Reject only if one plane excludes the entire box. Different
        // corners can maximize different planes when a beam crosses a wall.
        // Bounds are normalized to the radius (about ±1). An absolute guard
        // keeps rounded SAT contacts and the near-zero length case in WGSL.
        self.normals.iter().all(|&[nx, ny]| {
            let x = if nx < 0.0 { left } else { right };
            let y = if ny < 0.0 { top } else { bottom };
            nx * x + ny * y >= -f64::from(Self::GUARD)
        })
    }
}
