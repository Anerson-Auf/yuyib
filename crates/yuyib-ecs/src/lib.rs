//! ECS facade for Yuyib.
//!
//! The backend is deliberately isolated in this crate: public Yuyib modules
//! depend on this facade instead of scattering backend-specific imports.

#![forbid(unsafe_code)]

pub use bevy_ecs;

/// Render membership shared by 2D and 3D views. Untagged entities belong to
/// layer zero. This component never changes simulation or collision filters.
#[derive(bevy_ecs::prelude::Component, Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct ViewMask(u64);

impl ViewMask {
    /// Camera default. Accept every non-empty membership.
    pub const ALL: Self = Self(u64::MAX);
    /// No camera can see an entity on an empty mask.
    pub const NONE: Self = Self(0);
    /// Layer zero, including entities without the component.
    pub const BASE: Self = Self(1);

    /// Construct a membership or camera filter from independent bits.
    #[must_use]
    pub const fn from_bits(bits: u64) -> Self {
        Self(bits)
    }

    /// Raw mask for scene configuration or persistence.
    #[must_use]
    pub const fn bits(self) -> u64 {
        self.0
    }

    /// Test an optional ECS component against this camera.
    #[must_use]
    pub fn sees(self, member: Option<&Self>) -> bool {
        self.0 & member.copied().unwrap_or(Self::BASE).0 != 0
    }
}

/// Common ECS imports for applications built with Yuyib.
pub mod prelude {
    pub use crate::ViewMask;
    pub use bevy_ecs::prelude::*;
}
