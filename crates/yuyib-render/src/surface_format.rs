//! Presentation choices made once, before the surface and pipelines are used.

use super::{GpuTimingMode, RendererInitError, TextureFormat};

/// Requested encoding of the window's presentation attachment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SurfaceColorFormat {
    /// Keep the native preferred surface configuration.
    #[default]
    Preferred,
    /// Store normalized RGBA or BGRA channels directly. Suitable for
    /// display-referred pixel palettes and matching the offscreen RGBA8
    /// target without an additional encoding step.
    Unorm8,
    /// Encode linear shader outputs to sRGB in an RGBA8 or BGRA8 attachment.
    Srgb8,
}

/// Native renderer initialization. Changing the surface format does not
/// reinterpret texture metadata or change the offscreen renderer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RendererOptions {
    /// Presentation format. HDR post-processing may use a separate intermediate.
    pub surface_format: SurfaceColorFormat,
    /// Optional GPU timestamp queries.
    pub gpu_timings: GpuTimingMode,
}

impl SurfaceColorFormat {
    pub(super) fn select(
        self,
        preferred: TextureFormat,
        supported: &[TextureFormat],
    ) -> Result<TextureFormat, RendererInitError> {
        use TextureFormat::{Bgra8Unorm, Bgra8UnormSrgb, Rgba8Unorm, Rgba8UnormSrgb};
        let formats = match self {
            Self::Preferred => return Ok(preferred),
            Self::Unorm8 => [Bgra8Unorm, Rgba8Unorm],
            Self::Srgb8 => [Bgra8UnormSrgb, Rgba8UnormSrgb],
        };
        supported
            .iter()
            .copied()
            .find(|f| formats.contains(f))
            .ok_or(RendererInitError::UnsupportedColorFormat(self))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use TextureFormat::{Bgra8Unorm, Bgra8UnormSrgb, Rgba8Unorm, Rgba8UnormSrgb, Rgba16Float};

    #[test]
    fn surface_format_preserves_preference_or_requires_the_requested_encoding() {
        let supported = [
            Rgba16Float,
            Bgra8UnormSrgb,
            Rgba8Unorm,
            Bgra8Unorm,
            Rgba8UnormSrgb,
        ];
        let choose = |mode: SurfaceColorFormat| mode.select(supported[0], &supported).unwrap();
        assert_eq!(
            choose(RendererOptions::default().surface_format),
            Rgba16Float
        );
        assert_eq!(choose(SurfaceColorFormat::Unorm8), Rgba8Unorm);
        assert_eq!(choose(SurfaceColorFormat::Srgb8), Bgra8UnormSrgb);
        assert!(matches!(
            SurfaceColorFormat::Unorm8.select(Bgra8UnormSrgb, &[Bgra8UnormSrgb]),
            Err(RendererInitError::UnsupportedColorFormat(
                SurfaceColorFormat::Unorm8
            ))
        ));
    }
}
