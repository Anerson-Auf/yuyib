//! Screen-space ambient occlusion for the high-level 3D scene path.
//!
//! SSAO runs after opaque PBR into a half-resolution AO buffer, then multiplies
//! onto the colour target. The optional bilateral path reads viewport-local
//! depth for both separable blur passes and the full-resolution resolve.

mod gpu;

pub(crate) use gpu::GpuSsao;

use crate::{Camera3d, MeshRenderError};

/// Half-resolution SSAO policy for [`crate::Game3dScene::with_ssao`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SsaoPolicy {
    radius: f32,
    bias: f32,
    intensity: f32,
    sample_count: u32,
    depth_delta: Option<f32>,
}

impl SsaoPolicy {
    /// Creates validated SSAO settings.
    ///
    /// # Errors
    ///
    /// Rejects non-finite or non-positive radius/intensity, negative bias, or
    /// sample counts outside `4..=32`.
    pub fn new(
        radius: f32,
        bias: f32,
        intensity: f32,
        sample_count: u32,
    ) -> Result<Self, SsaoPolicyError> {
        if !radius.is_finite() || radius <= 0.0 {
            return Err(SsaoPolicyError::InvalidRadius);
        }
        if !bias.is_finite() || bias < 0.0 {
            return Err(SsaoPolicyError::InvalidBias);
        }
        if !intensity.is_finite() || intensity <= 0.0 {
            return Err(SsaoPolicyError::InvalidIntensity);
        }
        if !(4..=32).contains(&sample_count) {
            return Err(SsaoPolicyError::InvalidSampleCount);
        }
        Ok(Self {
            radius,
            bias,
            intensity,
            sample_count,
            depth_delta: None,
        })
    }

    /// Indoor / street playable preset: short radius, readable contact darkening.
    #[must_use]
    pub const fn street_city() -> Self {
        Self {
            radius: 0.55,
            bias: 0.025,
            intensity: 0.85,
            sample_count: 12,
            depth_delta: None,
        }
    }

    /// Enables two five-tap blur passes and a depth-aware four-tap upsample.
    /// Neighbours at or beyond this view-space depth difference contribute no
    /// weight. The filtered path also supports scoped render viewports.
    ///
    /// # Errors
    ///
    /// Returns [`SsaoPolicyError::InvalidDepthDelta`] for a non-normal or
    /// non-positive difference, or a difference larger than the sample radius.
    pub fn with_bilateral(mut self, max_depth_delta: f32) -> Result<Self, SsaoPolicyError> {
        if !max_depth_delta.is_normal() || max_depth_delta <= 0.0 || max_depth_delta > self.radius {
            return Err(SsaoPolicyError::InvalidDepthDelta);
        }
        self.depth_delta = Some(max_depth_delta);
        Ok(self)
    }

    /// Restores the default full-target linear upsample without blur.
    #[must_use]
    pub const fn without_bilateral(mut self) -> Self {
        self.depth_delta = None;
        self
    }

    /// View-space cutoff for both filtering stages, or `None` for linear sampling.
    #[must_use]
    pub const fn bilateral_depth_delta(self) -> Option<f32> {
        self.depth_delta
    }

    /// Approximate view-space sample radius.
    #[must_use]
    pub const fn radius(self) -> f32 {
        self.radius
    }

    /// Depth bias to reduce self-occlusion.
    #[must_use]
    pub const fn bias(self) -> f32 {
        self.bias
    }

    /// How strongly AO multiplies scene colour.
    #[must_use]
    pub const fn intensity(self) -> f32 {
        self.intensity
    }

    /// Hemisphere sample count.
    #[must_use]
    pub const fn sample_count(self) -> u32 {
        self.sample_count
    }
}

/// Invalid [`SsaoPolicy`] construction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SsaoPolicyError {
    /// Radius was non-finite or not positive.
    InvalidRadius,
    /// Bias was non-finite or negative.
    InvalidBias,
    /// Intensity was non-finite or not positive.
    InvalidIntensity,
    /// Sample count was outside the supported range.
    InvalidSampleCount,
    /// Bilateral cutoff was non-normal or outside `(0, radius]`.
    InvalidDepthDelta,
}

impl std::fmt::Display for SsaoPolicyError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::InvalidRadius => "SSAO radius must be finite and > 0",
            Self::InvalidBias => "SSAO bias must be finite and >= 0",
            Self::InvalidIntensity => "SSAO intensity must be finite and > 0",
            Self::InvalidSampleCount => "SSAO sample count must be in 4..=32",
            Self::InvalidDepthDelta => "SSAO depth delta must be normal and in (0, radius]",
        })
    }
}

impl std::error::Error for SsaoPolicyError {}

#[expect(
    clippy::cast_precision_loss,
    reason = "GPU texture dimensions fit the exact f32 integer range"
)]
fn dimensions(size: [u32; 2]) -> [f32; 2] {
    size.map(|n| n as f32)
}

fn projection_matrix(
    camera: Camera3d,
    surface_size: [u32; 2],
) -> Result<[f32; 16], MeshRenderError> {
    if surface_size[0] == 0 || surface_size[1] == 0 {
        return Err(MeshRenderError::InvalidCamera(
            "surface dimensions must be non-zero",
        ));
    }
    if !camera.vertical_fov_radians.is_finite()
        || camera.vertical_fov_radians <= 0.0
        || camera.vertical_fov_radians >= std::f32::consts::PI
    {
        return Err(MeshRenderError::InvalidCamera(
            "vertical field of view must be finite and between zero and pi",
        ));
    }
    if !camera.near.is_finite()
        || !camera.far.is_finite()
        || camera.near <= 0.0
        || camera.far <= camera.near
    {
        return Err(MeshRenderError::InvalidCamera(
            "clip planes must be finite with 0 < near < far",
        ));
    }
    let [width, height] = dimensions(surface_size);
    let aspect = width / height;
    let focal_length = 1.0 / (camera.vertical_fov_radians * 0.5).tan();
    Ok([
        focal_length / aspect,
        0.0,
        0.0,
        0.0,
        0.0,
        focal_length,
        0.0,
        0.0,
        0.0,
        0.0,
        camera.far / (camera.near - camera.far),
        -1.0,
        0.0,
        0.0,
        (camera.near * camera.far) / (camera.near - camera.far),
        0.0,
    ])
}

fn inverse_matrix4(m: [f32; 16]) -> Option<[f32; 16]> {
    let (a00, a01, a02, a03) = (m[0], m[1], m[2], m[3]);
    let (a10, a11, a12, a13) = (m[4], m[5], m[6], m[7]);
    let (a20, a21, a22, a23) = (m[8], m[9], m[10], m[11]);
    let (a30, a31, a32, a33) = (m[12], m[13], m[14], m[15]);

    let b00 = a00 * a11 - a01 * a10;
    let b01 = a00 * a12 - a02 * a10;
    let b02 = a00 * a13 - a03 * a10;
    let b03 = a01 * a12 - a02 * a11;
    let b04 = a01 * a13 - a03 * a11;
    let b05 = a02 * a13 - a03 * a12;
    let b06 = a20 * a31 - a21 * a30;
    let b07 = a20 * a32 - a22 * a30;
    let b08 = a20 * a33 - a23 * a30;
    let b09 = a21 * a32 - a22 * a31;
    let b10 = a21 * a33 - a23 * a31;
    let b11 = a22 * a33 - a23 * a32;

    let det = b00 * b11 - b01 * b10 + b02 * b09 + b03 * b08 - b04 * b07 + b05 * b06;
    if !det.is_finite() || det.abs() < 1e-12 {
        return None;
    }
    let inv_det = det.recip();
    Some([
        (a11 * b11 - a12 * b10 + a13 * b09) * inv_det,
        (a02 * b10 - a01 * b11 - a03 * b09) * inv_det,
        (a31 * b05 - a32 * b04 + a33 * b03) * inv_det,
        (a22 * b04 - a21 * b05 - a23 * b03) * inv_det,
        (a12 * b08 - a10 * b11 - a13 * b07) * inv_det,
        (a00 * b11 - a02 * b08 + a03 * b07) * inv_det,
        (a32 * b02 - a30 * b05 - a33 * b01) * inv_det,
        (a20 * b05 - a22 * b02 + a23 * b01) * inv_det,
        (a10 * b10 - a11 * b08 + a13 * b06) * inv_det,
        (a01 * b08 - a00 * b10 - a03 * b06) * inv_det,
        (a30 * b04 - a31 * b02 + a33 * b00) * inv_det,
        (a21 * b02 - a20 * b04 - a23 * b00) * inv_det,
        (a11 * b07 - a10 * b09 - a12 * b06) * inv_det,
        (a00 * b09 - a01 * b07 + a02 * b06) * inv_det,
        (a31 * b01 - a30 * b03 - a32 * b00) * inv_det,
        (a20 * b03 - a21 * b01 + a22 * b00) * inv_det,
    ])
}

#[cfg(test)]
mod tests {
    use super::{SsaoPolicy, SsaoPolicyError};

    #[test]
    fn street_city_preset_is_valid() {
        let policy = SsaoPolicy::street_city();
        assert_eq!(Ok(policy), SsaoPolicy::new(0.55, 0.025, 0.85, 12));
        assert!(policy.radius() > 0.0);
        assert!(policy.intensity() > 0.0);
        assert!((4..=32).contains(&policy.sample_count()));
    }

    #[test]
    fn rejects_zero_radius() {
        assert_eq!(
            SsaoPolicy::new(0.0, 0.01, 1.0, 8),
            Err(SsaoPolicyError::InvalidRadius)
        );
    }

    #[test]
    fn bilateral_is_explicit_and_reversible() {
        let policy = SsaoPolicy::street_city();
        assert_eq!(policy.bilateral_depth_delta(), None);
        let filtered = policy.with_bilateral(policy.radius()).unwrap();
        assert_eq!(filtered.bilateral_depth_delta(), Some(policy.radius()));
        assert_eq!(filtered.without_bilateral(), policy);
    }

    #[test]
    fn rejects_invalid_depth_cutoffs() {
        let policy = SsaoPolicy::street_city();
        for delta in [
            f32::NEG_INFINITY,
            -0.1,
            0.0,
            f32::from_bits(1),
            policy.radius().next_up(),
            f32::INFINITY,
            f32::NAN,
        ] {
            assert_eq!(
                policy.with_bilateral(delta),
                Err(SsaoPolicyError::InvalidDepthDelta)
            );
        }
    }

    #[test]
    fn all_ssao_shader_entries_validate() {
        let module = naga::front::wgsl::parse_str(include_str!("ssao/ssao.wgsl")).unwrap();
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap();
    }
}
