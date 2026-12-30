//! Frame-local FXAA masks in physical pixels.

use crate::{RenderFrame, RenderViewport, RenderViewportError};
use std::{error::Error, fmt};

#[cfg(test)]
mod tests;

/// Maximum number of non-overlapping FXAA regions in one frame.
pub const MAX_FXAA_VIEWS: usize = 4;
pub(super) const PARAM_BYTES: usize = 16 * (1 + MAX_FXAA_VIEWS);

/// Failure to register an FXAA region for this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FxaaError {
    /// This target has no FXAA pass.
    Disabled,
    /// The requested area is outside the surface or the current viewport.
    InvalidViewport(RenderViewportError),
    /// Two registered regions would share at least one pixel.
    OverlappingViews,
    /// All [`MAX_FXAA_VIEWS`] regions have been registered.
    TooManyViews,
}

impl fmt::Display for FxaaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Disabled => "no FXAA pass for this target",
            Self::InvalidViewport(error) => return error.fmt(f),
            Self::OverlappingViews => "FXAA views must not overlap",
            Self::TooManyViews => "at most four FXAA views per frame",
        })
    }
}

impl Error for FxaaError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::InvalidViewport(error) => Some(error),
            _ => None,
        }
    }
}

impl RenderFrame<'_> {
    /// Restricts FXAA to the registered viewports for this frame. Without
    /// registrations the configured FXAA pass still filters the whole frame.
    /// Each view samples only its own tone-mapped pixels. Outside pixels
    /// and alpha pass through unchanged. Bloom is registered independently
    /// with [`Self::add_bloom_view`].
    ///
    /// # Errors
    ///
    /// Returns [`FxaaError`] for targets without FXAA, overlapping regions
    /// or more than [`MAX_FXAA_VIEWS`] regions. Existing registrations remain.
    pub fn add_fxaa_view(&mut self) -> Result<(), FxaaError> {
        self.add_fxaa_region(self.viewport)
    }

    /// Registers a sub-rectangle in physical surface coordinates without
    /// opening a draw viewport or allocating a depth attachment. Use
    /// [`Self::add_fxaa_view`] when already drawing inside that viewport.
    ///
    /// # Errors
    ///
    /// Returns [`FxaaError::InvalidViewport`] for a rectangle outside the
    /// surface or the current viewport. Other errors and the per-frame limit
    /// are shared with [`Self::add_fxaa_view`].
    pub fn add_fxaa_region(&mut self, area: RenderViewport) -> Result<(), FxaaError> {
        let effects = self
            .frame_effects
            .as_deref_mut()
            .filter(|effects| effects.fxaa_enabled)
            .ok_or(FxaaError::Disabled)?;
        area.validate_within([self.width, self.height])
            .and_then(|()| area.validate_within_parent(self.viewport))
            .map_err(FxaaError::InvalidViewport)?;
        register(&mut effects.fxaa_views, area)
    }
}

fn register(views: &mut Vec<RenderViewport>, viewport: RenderViewport) -> Result<(), FxaaError> {
    super::state::register_view(
        views,
        viewport,
        MAX_FXAA_VIEWS,
        FxaaError::OverlappingViews,
        FxaaError::TooManyViews,
    )
}

// Header and active rectangles are written once per frame. Inclusive maxima
// let both the membership check and every clamped textureLoad use the same bounds.
pub(super) fn pack_views<'a>(
    bytes: &'a mut [u8; PARAM_BYTES],
    views: &[RenderViewport],
) -> &'a [u8] {
    debug_assert!(views.len() <= MAX_FXAA_VIEWS);
    let count = u32::try_from(views.len()).expect("bounded FXAA view count");
    bytes[12..16].copy_from_slice(&count.to_ne_bytes());
    for (view, entry) in views.iter().zip(bytes[16..].as_chunks_mut::<16>().0) {
        let bounds = [
            view.x(),
            view.y(),
            view.x() + view.width() - 1,
            view.y() + view.height() - 1,
        ];
        entry.copy_from_slice(bounds.map(u32::to_ne_bytes).as_flattened());
    }
    &bytes[..16 * (1 + views.len())]
}
