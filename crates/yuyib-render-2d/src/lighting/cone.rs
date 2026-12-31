use super::LightingError2d;

/// Angular falloff for a [`PointLight2d`](crate::PointLight2d). Both half-angles
/// are measured from the axis in radians with `0 <= inner <= outer <= π`.
/// The centre retains its radial intensity. Equal half-angles give a hard edge.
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
        // Store cosine bounds in ascending order for the shader's smoothstep.
        let (y, x) = self.direction_radians.sin_cos();
        [
            x,
            y,
            self.outer_half_angle.cos(),
            self.inner_half_angle.cos(),
        ]
    }
}
