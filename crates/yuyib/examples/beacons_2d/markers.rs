//! Placement shared by the world and the minimap, in each view's own pixels.

use std::iter::once;
use yuyib::ui::{Point, Rect, Size};

/// One view's numbered pins, placed in route order for a single frame.
pub struct MarkerLayout {
    bounds: Rect,
    edge: u32,
    origins: [Point; 4],
    count: usize,
}

impl MarkerLayout {
    /// Bounds, edge length and anchors all use the same pixel coordinates.
    #[must_use]
    pub fn new(bounds: Rect, edge: u32) -> Self {
        Self {
            bounds,
            edge,
            origins: [Point::default(); 4],
            count: 0,
        }
    }

    /// Align the bottom centre with the anchor. After fitting to the view,
    /// allow at most one pin width of displacement per axis to avoid overlap.
    /// Hidden or crowded anchors consume no space.
    pub fn place(&mut self, anchor: Point) -> Option<Rect> {
        if self.count == self.origins.len() || self.edge == 0 || !self.bounds.contains(anchor) {
            return None;
        }
        let edge = i32::try_from(self.edge).ok()?;
        let fit = |start: i32, span: u32, preferred: i32| {
            // Match Rect::contains even when the exclusive end saturates.
            let end = start.saturating_add(i32::try_from(span).unwrap_or(i32::MAX));
            let last = end.checked_sub(edge)?;
            if last < start {
                return None;
            }
            let at = preferred.clamp(start, last);
            let range = start.max(at.saturating_sub(edge))..=last.min(at.saturating_add(edge));
            Some((at, range))
        };
        let Rect { origin, size } = self.bounds;
        let (x, xs) = fit(origin.x, size.width, anchor.x.saturating_sub(edge / 2))?;
        let (y, ys) = fit(origin.y, size.height, anchor.y.saturating_sub(edge))?;
        let used = &self.origins[..self.count];
        let free = |p: &Point| {
            used.iter().all(|other| {
                p.x.abs_diff(other.x) >= self.edge || p.y.abs_diff(other.y) >= self.edge
            })
        };
        let mut origin = Point::new(x, y);
        if !free(&origin) {
            // The nearest free square stays aligned or touches an existing
            // edge on each axis. At most seven candidates per axis.
            let sides = |v: i32| [v.saturating_sub(edge), v.saturating_add(edge)];
            let columns = once(x).chain(used.iter().flat_map(|p| sides(p.x)));
            let rows = once(y).chain(used.iter().flat_map(|p| sides(p.y)));
            origin = columns
                .filter(|col| xs.contains(col))
                .flat_map(|col| rows.clone().map(move |row| Point::new(col, row)))
                .filter(|p| ys.contains(&p.y))
                .filter(free)
                .min_by_key(|p| {
                    let dx = u64::from(p.x.abs_diff(x));
                    let dy = u64::from(p.y.abs_diff(y));
                    // For equal distances, keep the tips on the same row.
                    (dx * dx + dy * dy, dy)
                })?;
        }
        self.origins[self.count] = origin;
        self.count += 1;
        Some(Rect {
            origin,
            size: Size::new(self.edge, self.edge),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, w: u32, h: u32) -> Rect {
        Rect {
            origin: Point::new(x, y),
            size: Size::new(w, h),
        }
    }

    #[test]
    fn offscreen_anchors_are_skipped_and_corner_pins_stay_whole() {
        let mut layout = MarkerLayout::new(rect(-20, 10, 120, 90), 9);
        for (x, y) in [(-21, 10), (100, 10), (0, 9), (0, 100)] {
            assert_eq!(layout.place(Point::new(x, y)), None);
        }
        for (x, left) in [(-20, -20), (99, 91)] {
            for (y, top) in [(10, 10), (99, 90)] {
                assert_eq!(layout.place(Point::new(x, y)), Some(rect(left, top, 9, 9)));
            }
        }
        assert_eq!(layout.place(Point::new(50, 50)), None);
    }

    #[test]
    fn neighbouring_and_revisited_cells_keep_separate_numbers_near_their_anchors() {
        let a = Point::new(100, 100);
        let anchors = [a, Point::new(103, 101), a, Point::new(99, 97)];
        for edge in [9, 18, 25, 36] {
            let mut layout = MarkerLayout::new(rect(0, 0, 200, 200), edge);
            let pins = anchors.map(|p| layout.place(p).unwrap());
            let e = i32::try_from(edge).unwrap();
            assert_eq!(pins[0], rect(a.x - e / 2, a.y - e, edge, edge));
            for (i, pin) in pins.iter().enumerate() {
                let p = pin.origin;
                assert_eq!(pin.size, Size::new(edge, edge));
                assert!((p.x + e / 2).abs_diff(anchors[i].x) <= edge);
                assert!((p.y + e).abs_diff(anchors[i].y) <= edge);
                for other in &pins[..i] {
                    assert!(
                        p.x.abs_diff(other.origin.x) >= edge
                            || p.y.abs_diff(other.origin.y) >= edge
                    );
                }
            }
        }
    }

    #[test]
    fn repeated_corner_uses_two_rows_only_if_they_fit() {
        let at = Point::new(0, 0);
        let mut layout = MarkerLayout::new(rect(0, 0, 18, 18), 9);
        for (x, y) in [(0, 0), (9, 0), (0, 9), (9, 9)] {
            assert_eq!(layout.place(at), Some(rect(x, y, 9, 9)));
        }
        let mut narrow = MarkerLayout::new(rect(0, 0, 17, 9), 9);
        assert!(narrow.place(at).is_some());
        assert_eq!(narrow.place(at), None);
        assert_eq!(MarkerLayout::new(rect(0, 0, 9, 8), 9).place(at), None);
    }

    #[test]
    fn a_crowded_point_does_not_push_a_pin_to_a_distant_free_row() {
        let mut layout = MarkerLayout::new(rect(0, 0, 9, 90), 9);
        let at = Point::new(4, 45);
        for top in [36, 27, 45] {
            assert_eq!(layout.place(at), Some(rect(0, top, 9, 9)));
        }
        assert_eq!(layout.place(at), None);
        assert_eq!(layout.place(Point::new(4, 80)), Some(rect(0, 71, 9, 9)));
    }

    #[test]
    fn extreme_coordinates_do_not_wrap_or_allow_partial_squares() {
        let (lo, hi) = (i32::MIN, i32::MAX);
        let anchor = Point::new(hi - 1, lo);
        let bounds = rect(hi - 9, lo, u32::MAX, u32::MAX);
        let mut layout = MarkerLayout::new(bounds, 9);
        assert_eq!(layout.place(anchor), Some(rect(hi - 9, lo, 9, 9)));
        assert_eq!(layout.place(Point::new(hi, lo)), None);
        for edge in [0, 10, u32::MAX] {
            assert_eq!(MarkerLayout::new(bounds, edge).place(anchor), None);
        }
        let mut tiny = MarkerLayout::new(rect(lo, lo, 1, 1), 9);
        assert_eq!(tiny.place(Point::new(lo, lo)), None);

        let mut huge = MarkerLayout::new(rect(0, 0, u32::MAX, u32::MAX), 1_000_000_000);
        for _ in 0..4 {
            assert!(huge.place(Point::new(0, 0)).is_some());
        }
    }
}
