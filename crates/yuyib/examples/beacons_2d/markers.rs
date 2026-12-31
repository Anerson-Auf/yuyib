//! Placement shared by the world and the minimap, in each view's own pixels.

use std::iter::once;
use yuyib::ui::{Point, Rect, Size};

// Match Rect::contains even when the exclusive end saturates.
fn axis_end(start: i32, span: u32) -> i32 {
    start.saturating_add(i32::try_from(span).unwrap_or(i32::MAX))
}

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

    /// Clip the projected cell centre before lifting the pin in physical pixels.
    /// Keep a visible tower's pin at the top edge when its roof leaves the view.
    pub fn place_world(&mut self, [x, y]: [f32; 2], lift: f32) -> Option<Rect> {
        if !lift.is_finite() {
            return None;
        }
        let pixel = |start, span, center: f32, offset: f32| {
            // Widen before comparing with integer bounds or applying the lift.
            // The half-open range also excludes NaN and both infinities.
            let end = axis_end(start, span);
            let c = f64::from(center);
            if !(f64::from(start)..f64::from(end)).contains(&c) {
                return None;
            }
            let rounded = (c - f64::from(offset)).round();
            Some(rounded.clamp(f64::from(start), f64::from(end - 1)) as i32)
        };
        let Rect { origin, size } = self.bounds;
        self.place(Point::new(
            pixel(origin.x, size.width, x, 0.)?,
            pixel(origin.y, size.height, y, lift)?,
        ))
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
            let last = axis_end(start, span).checked_sub(edge)?;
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
            // Stay aligned or touch an existing edge on each axis.
            // At most seven candidates per axis.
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
                    // Rounding two anchors can change their separation by one
                    // pixel. Favour the same row within that margin, then up
                    // over down and left over right for symmetric choices.
                    let cost = if dy == 0 {
                        dx.saturating_sub(1).pow(2)
                    } else {
                        dx * dx + dy * dy
                    };
                    (cost, dy, p.y > y, p.x > x)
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
    fn world_tower_stays_at_the_top_until_its_centre_leaves_the_view() {
        let project = |y| MarkerLayout::new(rect(0, 0, 500, 400), 21).place_world([100., y], 56.);
        assert_eq!(project(55.9), Some(rect(90, 0, 21, 21)));
        assert_eq!(project(56.1), project(55.9));
        assert_eq!(project(78.), Some(rect(90, 1, 21, 21)));
        assert_eq!(project(-0.1), None);
        assert_eq!(project(400.), None);
        assert_eq!(project(450.), None);
    }

    #[test]
    fn world_clips_before_rounding_and_rejects_nonfinite_inputs() {
        let mut layout = MarkerLayout::new(rect(-20, 10, 120, 90), 9);
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(layout.place_world([bad, 20.], 0.), None);
            assert_eq!(layout.place_world([20., bad], 0.), None);
            assert_eq!(layout.place_world([20., 20.], bad), None);
        }
        assert_eq!(layout.place_world([-20.1, 20.], 0.), None);
        assert_eq!(layout.place_world([100., 20.], 0.), None);
        assert_eq!(
            layout.place_world([-20., 10.], f32::MAX),
            Some(rect(-20, 10, 9, 9))
        );
        assert_eq!(
            layout.place_world([99.9, 99.9], 0.),
            Some(rect(91, 90, 9, 9))
        );
    }

    #[test]
    fn rounding_a_diagonal_by_one_pixel_does_not_swap_sides() {
        let second = |x, y| {
            let mut layout = MarkerLayout::new(rect(0, 0, 200, 200), 21);
            layout.place_world([100., 100.], 0.).unwrap();
            layout.place_world([x, y], 0.).unwrap().origin
        };
        // The rounded separation changes from (11, 11) to (10, 11).
        assert_eq!(second(110.6, 110.6), Point::new(111, 90));
        assert_eq!(second(110.4, 110.6), second(110.6, 110.6));
        assert_eq!(second(89.4, 89.4), Point::new(69, 68));
        assert_eq!(second(89.6, 89.4), second(89.4, 89.4));
        // A clearly shorter vertical displacement must still win.
        assert_eq!(second(109., 111.), Point::new(99, 100));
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
