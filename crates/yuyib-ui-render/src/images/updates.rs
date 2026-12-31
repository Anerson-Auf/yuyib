//! Partial RGBA8 writes. Keep only the bounds of past edits. Every
//! renderer reads the latest pixels and can catch up independently.

use super::{Arc, Source, UiImageError, UiImageId, UiImages};
use std::collections::VecDeque;
use yuyib_ui::{Rect, Size};

const HISTORY: usize = 16;

#[derive(Clone, Copy)]
pub(super) struct Region {
    pub left: u32,
    pub top: u32,
    pub width: u32,
    pub height: u32,
}

impl Region {
    fn new(bounds: Rect, size: Size) -> Option<Self> {
        let left = u32::try_from(bounds.origin.x).ok()?;
        let top = u32::try_from(bounds.origin.y).ok()?;
        let Size { width, height } = bounds.size;
        (width > 0
            && height > 0
            && left.checked_add(width)? <= size.width
            && top.checked_add(height)? <= size.height)
            .then_some(Self {
                left,
                top,
                width,
                height,
            })
    }

    pub(super) fn len(self) -> usize {
        self.width as usize * self.height as usize * 4
    }

    pub(super) fn offset(self, size: Size) -> usize {
        (self.top as usize * size.width as usize + self.left as usize) * 4
    }

    fn union(self, other: Self) -> Self {
        let left = self.left.min(other.left);
        let top = self.top.min(other.top);
        Self {
            left,
            top,
            width: (self.left + self.width).max(other.left + other.width) - left,
            height: (self.top + self.height).max(other.top + other.height) - top,
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct History {
    pub revision: u64,
    recent: VecDeque<Region>,
}

impl History {
    pub(super) fn since(&self, revision: u64) -> Option<Region> {
        let count = usize::try_from(self.revision.checked_sub(revision)?).ok()?;
        (count <= self.recent.len()).then_some(())?;
        self.recent
            .iter()
            .rev()
            .take(count)
            .copied()
            .reduce(Region::union)
    }
}

impl Source {
    fn patch(&mut self, area: Region, pixels: &[u8]) -> bool {
        let pitch = self.size.width as usize * 4;
        let row = area.width as usize * 4;
        let mut changed = false;
        let base = area.offset(self.size);
        for (src, dst) in pixels
            .chunks_exact(row)
            .zip(self.pixels[base..].chunks_mut(pitch))
        {
            if &dst[..row] != src {
                dst[..row].copy_from_slice(src);
                changed = true;
            }
        }
        if changed {
            if self.history.revision == u64::MAX {
                self.identity = Arc::new(());
                self.history = History::default();
            }
            if self.history.recent.len() == HISTORY {
                self.history.recent.pop_front();
            }
            self.history.revision += 1;
            self.history.recent.push_back(area);
        }
        changed
    }
}

impl UiImages {
    /// Updates a nonempty rectangle of a registered image in place. Supply
    /// exactly `width * height * 4` tightly packed RGBA8 bytes, top row
    /// first. Identical pixels return `false` and consume no upload budget.
    ///
    /// Each renderer coalesces the last 16 changed rectangles into one
    /// bounding upload. A cold or older renderer uploads the full source.
    /// Editing an image already drawn in the same frame also needs a fresh
    /// full upload, preserving the pixels referenced by the earlier pass.
    ///
    /// # Errors
    ///
    /// Returns an error before writing any pixels for an unknown key, an
    /// out-of-bounds destination, an empty area or a byte count mismatch.
    pub fn patch_rgba8(
        &self,
        id: UiImageId,
        bounds: Rect,
        pixels: &[u8],
    ) -> Result<bool, UiImageError> {
        let mut catalog = self.sources.borrow_mut();
        let source = catalog
            .entries
            .get_mut(&id)
            .ok_or(UiImageError::Missing(id))?;
        let area = Region::new(bounds, source.size).ok_or(UiImageError::InvalidRegion {
            id,
            bounds,
            size: source.size,
        })?;
        let expected = area.len();
        if pixels.len() != expected {
            return Err(UiImageError::InvalidLength {
                id,
                expected,
                actual: pixels.len(),
            });
        }
        Ok(Arc::make_mut(source).patch(area, pixels))
    }
}
