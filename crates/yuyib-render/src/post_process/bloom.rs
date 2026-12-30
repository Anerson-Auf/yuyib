//! Independent, frame-local HDR bloom regions.

mod gpu;
#[cfg(test)]
mod tests;

pub(super) use gpu::{BloomInputs, BloomResources};

use super::BloomConfig;
use crate::{RenderFrame, RenderViewport};
use std::{error::Error, fmt};

/// Maximum non-overlapping bloom regions per frame.
pub const MAX_BLOOM_VIEWS: usize = 4;
/// Upper bound on the number of scene texels metered per region.
pub const MAX_BLOOM_METER_SAMPLES: usize = 32 * 32;

/// How the bright pass picks a threshold before tone mapping.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum BloomThresholdMode {
    /// Use the configured scene-linear threshold regardless of exposure.
    #[default]
    Fixed,
    /// Meter the current region on the GPU. The configured threshold becomes
    /// the minimum in exposed linear RGB. No temporal history is used.
    Adaptive {
        /// Scale for the mean of the clipped, exposed Rec. 709 luminances (1..=16).
        multiplier: f32,
        /// Ceiling after exposure, greater than the minimum and at most 64.
        maximum: f32,
    },
}

impl BloomConfig {
    /// Selects the extraction policy without changing intensity or soft knee.
    ///
    /// # Errors
    ///
    /// Adaptive mode requires a floor of at least 1/256, a higher ceiling at
    /// most 64, a multiplier in 1..=16 and an intensity in 0..=16. Values
    /// must be finite. Fixed mode keeps the original parameter range.
    pub fn with_threshold_mode(mut self, mode: BloomThresholdMode) -> Result<Self, BloomError> {
        if let BloomThresholdMode::Adaptive {
            multiplier,
            maximum,
        } = mode
        {
            if !(1.0 / 256.0..64.0).contains(&self.threshold) {
                return Err(BloomError::InvalidMinimum);
            }
            if !maximum.is_finite() || maximum <= self.threshold || maximum > 64.0 {
                return Err(BloomError::InvalidMaximum);
            }
            if !(1.0..=16.0).contains(&multiplier) {
                return Err(BloomError::InvalidMultiplier);
            }
            if self.intensity > 16.0 {
                return Err(BloomError::InvalidIntensity);
            }
        }
        self.mode = mode;
        Ok(self)
    }

    /// The fixed or adaptive bright-pass policy.
    #[must_use]
    pub const fn threshold_mode(self) -> BloomThresholdMode {
        self.mode
    }
}

/// Invalid adaptive settings or an unusable bloom region.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BloomError {
    /// The configured adaptive minimum lies outside [1/256, 64).
    InvalidMinimum,
    /// The ceiling is outside (minimum, 64].
    InvalidMaximum,
    /// Luminance scale outside 1..=16.
    InvalidMultiplier,
    /// Adaptive intensity exceeds 16.
    InvalidIntensity,
    /// The target has no bloom pass.
    Disabled,
    /// The new rectangle would share pixels with another bloom view.
    OverlappingViews,
    /// The frame already contains [`MAX_BLOOM_VIEWS`] regions.
    TooManyViews,
}

impl fmt::Display for BloomError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidMinimum => "adaptive bloom minimum must be in [1/256, 64)",
            Self::InvalidMaximum => {
                "adaptive bloom maximum must exceed the minimum and be at most 64"
            }
            Self::InvalidMultiplier => "adaptive bloom multiplier must be in 1..=16",
            Self::InvalidIntensity => "adaptive bloom intensity must be in 0..=16",
            Self::Disabled => "no HDR bloom pass for this target",
            Self::OverlappingViews => "bloom views must not overlap",
            Self::TooManyViews => "at most four bloom views per frame",
        })
    }
}

impl Error for BloomError {}

impl RenderFrame<'_> {
    /// Adds the current viewport to the bloom pass for this frame. Without
    /// registrations bloom covers the whole target. With registrations, only
    /// the listed regions bloom. Each gets its own meter and blur pyramid.
    ///
    /// # Errors
    ///
    /// Returns [`BloomError`] for targets without bloom, overlapping regions
    /// and more than [`MAX_BLOOM_VIEWS`] regions. Existing registrations remain.
    pub fn add_bloom_view(&mut self) -> Result<(), BloomError> {
        let effects = self
            .frame_effects
            .as_deref_mut()
            .filter(|effects| effects.bloom_enabled)
            .ok_or(BloomError::Disabled)?;
        register(&mut effects.bloom_views, self.viewport)
    }
}

fn register(views: &mut Vec<RenderViewport>, viewport: RenderViewport) -> Result<(), BloomError> {
    if views.iter().any(|&v| intersection(v, viewport).is_some()) {
        return Err(BloomError::OverlappingViews);
    }
    if views.len() >= MAX_BLOOM_VIEWS {
        return Err(BloomError::TooManyViews);
    }
    views.push(viewport);
    Ok(())
}

pub(super) fn intersection(a: RenderViewport, b: RenderViewport) -> Option<RenderViewport> {
    let x = a.x().max(b.x());
    let y = a.y().max(b.y());
    let right = (a.x() + a.width()).min(b.x() + b.width());
    let bottom = (a.y() + a.height()).min(b.y() + b.height());
    RenderViewport::new(x, y, right.saturating_sub(x), bottom.saturating_sub(y)).ok()
}
