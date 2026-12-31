//! Partial RGBA8 writes. Keep only the bounds of past edits. Every
//! renderer reads the latest pixels and can catch up independently.

use super::{Arc, Source, UiImageError, UiImageId, UiImages};
use std::collections::VecDeque;
use yuyib_ui::{Point, Rect, Size};

#[cfg(test)]
mod tests;

const HISTORY: usize = 16;

#[derive(Clone, Copy, Default)]
pub(super) struct Region {
    pub left: u32,
    pub top: u32,
    pub width: u32,
    pub height: u32,
}

impl Region {
    pub(super) fn full(size: Size) -> Self {
        Self {
            left: 0,
            top: 0,
            width: size.width,
            height: size.height,
        }
    }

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

    fn merge(self, other: Self) -> (Self, isize) {
        let union = self.union(other);
        // Every region fits the validated source (at most isize::MAX bytes).
        // Subtract one area first: both operands fit, even for overlapping
        // rectangles where combining the two writes saves bytes.
        let growth = union.len() - self.len();
        (union, growth.cast_signed() - other.len().cast_signed())
    }
}

// A revision owns only a small set of dirty rectangles. Keep distant
// observers separate without allocating a row list for a large image.
// Merge cheap gaps (up to 16 x 16 RGBA8 texels) instead of issuing a
// separate queue command for every small cluster of pixels.
const MAX_REGIONS: usize = 8;
const MERGE_BYTES: usize = 16 * 16 * 4;

#[derive(Clone, Default)]
pub(super) struct Damage {
    slots: [Region; MAX_REGIONS],
    count: usize,
}

impl Damage {
    fn one(area: Region) -> Self {
        let mut result = Self::default();
        result.slots[0] = area;
        result.count = 1;
        result
    }

    pub(super) fn regions(&self) -> &[Region] {
        &self.slots[..self.count]
    }

    pub(super) fn bytes(&self) -> usize {
        self.regions()
            .iter()
            .fold(0usize, |n, r| n.saturating_add(r.len()))
    }

    fn extend(&mut self, area: Region) {
        let mut best = (isize::MAX, 0, area);
        for (i, &existing) in self.regions().iter().enumerate() {
            let (union, cost) = existing.merge(area);
            if union.len() == existing.len() {
                return;
            }
            if cost < best.0 {
                best = (cost, i, union);
            }
        }
        if self.count < MAX_REGIONS && best.0 > MERGE_BYTES.cast_signed() {
            self.slots[self.count] = area;
            self.count += 1;
            return;
        }
        if self.count == MAX_REGIONS {
            // Only a full plan needs the other 28 pairs. Prefer the
            // incoming merge on ties, then the first pair in slot order.
            let mut freed = None;
            for (i, &a) in self.slots.iter().enumerate() {
                for (j, &b) in self.slots[..i].iter().enumerate() {
                    let (union, cost) = a.merge(b);
                    if cost < best.0 {
                        best = (cost, j, union);
                        freed = Some(i);
                    }
                }
            }
            if let Some(i) = freed {
                self.slots[i] = area;
            }
        }
        self.slots[best.1] = best.2;
    }

    fn compact(self) -> Self {
        if self.count < 2 {
            return self;
        }
        // Overlapping groups or dense edits can make the union cheaper.
        // Never charge more bytes than a single bounding rectangle.
        let bounds = self
            .regions()
            .iter()
            .copied()
            .reduce(Region::union)
            .expect("nonempty damage");
        if self.bytes().saturating_add((self.count - 1) * MERGE_BYTES) >= bounds.len() {
            Self::one(bounds)
        } else {
            self
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct History {
    pub revision: u64,
    recent: VecDeque<Damage>,
}

impl History {
    pub(super) fn since(&self, revision: u64) -> Option<Damage> {
        let count = usize::try_from(self.revision.checked_sub(revision)?).ok()?;
        if count == 0 || count > self.recent.len() {
            return None;
        }
        let mut damage = Damage::default();
        for change in self.recent.iter().skip(self.recent.len() - count) {
            for &area in change.regions() {
                damage.extend(area);
            }
        }
        Some(damage.compact())
    }
}

impl Source {
    pub(super) fn damage_since(&self, revision: u64) -> Damage {
        self.history
            .since(revision)
            .unwrap_or_else(|| Damage::one(Region::full(self.size)))
    }

    fn record(&mut self, damage: Damage) {
        if self.history.revision == u64::MAX {
            self.identity = Arc::new(());
            self.history = History::default();
        }
        if self.history.recent.len() == HISTORY {
            self.history.recent.pop_front();
        }
        self.history.revision += 1;
        self.history.recent.push_back(damage);
    }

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
            self.record(Damage::one(area));
        }
        changed
    }
}

impl UiImages {
    /// Apply scattered RGBA8 texels, e.g. the cells in a fog-of-war delta.
    /// Points are zero-based coordinates within the image. All writes in
    /// the slice share one revision, regardless of the number of cells.
    ///
    /// Repeated points are written in order. Returns the number of writes
    /// that changed a pixel, including successive edits to the same point.
    /// An empty or entirely unchanged batch spends no history or GPU budget.
    ///
    /// # Errors
    /// Rejects a missing image or any out-of-bounds point before writing.
    pub fn patch_pixels_rgba8(
        &self,
        id: UiImageId,
        edits: &[(Point, [u8; 4])],
    ) -> Result<usize, UiImageError> {
        let mut catalog = self.sources.borrow_mut();
        let source = catalog
            .entries
            .get_mut(&id)
            .ok_or(UiImageError::Missing(id))?;
        let size = source.size;
        let pixel = |origin| Rect {
            origin,
            size: Size::new(1, 1),
        };
        for &(point, _) in edits {
            let bounds = pixel(point);
            if Region::new(bounds, size).is_none() {
                return Err(UiImageError::InvalidRegion { id, bounds, size });
            }
        }

        let source = Arc::make_mut(source);
        let mut damage = Damage::default();
        let mut changed = 0;
        for &(point, color) in edits {
            let region = Region::new(pixel(point), size).expect("validated pixel");
            let offset = region.offset(size);
            let dst = &mut source.pixels[offset..offset + 4];
            if dst != color {
                dst.copy_from_slice(&color);
                damage.extend(region);
                changed += 1;
            }
        }
        if changed != 0 {
            source.record(damage.compact());
        }
        Ok(changed)
    }

    /// Updates a nonempty rectangle of a registered image in place. Supply
    /// exactly `width * height * 4` tightly packed RGBA8 bytes, top row
    /// first. Identical pixels return `false` and consume no upload budget.
    ///
    /// Each renderer coalesces up to 16 revisions into at most eight
    /// rectangles per image publication. The sum of their byte counts
    /// never exceeds a single bounding rectangle. A cold or older renderer
    /// uploads the full source. An older renderer can refresh its existing
    /// texture in place even after the history expires.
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
