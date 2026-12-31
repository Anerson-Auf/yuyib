use super::Canvas;

/// Rows of a 3×5 route number, top first and bit 2 on the left.
/// Numbers outside `1..=4` have a blank glyph.
#[must_use]
pub fn waypoint_digit(number: usize) -> [u8; 5] {
    match number {
        1 => [0b010, 0b110, 0b010, 0b010, 0b111],
        2 => [0b111, 0b001, 0b111, 0b100, 0b111],
        3 => [0b111, 0b001, 0b011, 0b001, 0b111],
        4 => [0b101, 0b101, 0b111, 0b001, 0b001],
        _ => [0; 5],
    }
}

pub(super) fn paint(c: &mut Canvas, digit: [u8; 5]) {
    // Each band gives y, height and the half-widths of the outline, brass
    // rim and inset. The tip straddles the same centre line as the digit.
    for (y, h, outer, rim, face) in [
        (1, 1, 6, 0, 0),
        (2, 1, 8, 5, 0),
        (3, 1, 9, 7, 0),
        (4, 1, 10, 8, 5),
        (5, 1, 10, 8, 6),
        (6, 9, 11, 9, 7),
        (15, 1, 10, 8, 6),
        (16, 1, 10, 8, 5),
        (17, 1, 9, 7, 4),
        (18, 1, 7, 5, 0),
        (19, 1, 5, 3, 0),
        (20, 1, 4, 2, 0),
        (21, 1, 2, 0, 0),
        (22, 1, 1, 0, 0),
    ] {
        let (left, right) = match y {
            1..=4 => (0xffef9c, 0xffd568),
            5..=14 => (0xffd568, 0xf6a039),
            _ => (0xffbc47, 0xd47d2c),
        };
        c.rect(12 - outer, y, outer * 2, h, 0x0a1a2e);
        c.rect(12 - rim, y, rim, h, left);
        c.rect(12, y, rim, h, right);
        c.rect(12 - face, y, face * 2, h, 0x122d48);
    }
    c.rect(3, 6, 1, 3, 0xfff5be);
    c.rect(10, 18, 2, 2, 0xffdf73);

    // Widen the outer strokes while keeping the middle one on the axis.
    for (y, row) in (6..16).step_by(2).zip(digit) {
        for (bit, x, width) in [(0b100_u8, 8, 3), (0b010, 11, 2), (0b001, 13, 3)] {
            if row & bit != 0 {
                c.rect(x, y, width, 2, 0xfff8d4);
            }
        }
    }
}

#[test]
fn waypoint_digits_are_distinct_and_use_only_three_bits() {
    for n in [0, 5, usize::MAX] {
        assert_eq!(waypoint_digit(n), [0; 5]);
    }
    for n in 1..=4 {
        let rows = waypoint_digit(n);
        assert!(rows.into_iter().all(|row| (1..=7).contains(&row)));
        assert!((1..n).all(|earlier| waypoint_digit(earlier) != rows));
    }
    assert_eq!(waypoint_digit(2)[3], 0b100);
    assert_eq!(waypoint_digit(3)[3], 0b001);
}

#[test]
fn waypoint_pins_fit_the_atlas_and_keep_their_digits_at_world_sizes() {
    use super::{COURSE_HOVER, EDGE, LAST, SIDE, TILE, WAYPOINT, atlas};

    assert_eq!((COURSE_HOVER, WAYPOINT, LAST), (58, 59, 62));
    let pixels = atlas();
    assert_eq!(pixels.len(), 192 * 192 * 4);
    for key in WAYPOINT..=LAST {
        let pixel = |x: u32, y: u32| -> [u8; 4] {
            let col = key % SIDE * TILE + x;
            let row = key / SIDE * TILE + y;
            let at = ((row * EDGE + col) * 4) as usize;
            pixels[at..at + 4].try_into().unwrap()
        };
        for i in 0..TILE {
            for (x, y) in [(0, i), (TILE - 1, i), (i, 0), (i, TILE - 1)] {
                assert_eq!(pixel(x, y)[3], 0);
            }
            let tip: u8 = if matches!(i, 11 | 12) { 255 } else { 0 };
            assert_eq!(pixel(i, 22)[3], tip);
        }
        let [r, g, b, a] = pixel(1, 10);
        assert!(a == 255 && r < b && g < b && b < 80);
        let [r, g, b, a] = pixel(3, 10);
        assert!(a == 255 && r > g && g > 180 && b < g);

        // Read the glyph back at the closest destination pixels under
        // nearest sampling. Each cell must be opaque and clearly light or dark.
        for size in 17_u32..=25 {
            let sample = |p: u32| (2 * (p * size / TILE) + 1) * TILE / (2 * size);
            let mut rows = [0_u8; 5];
            for (row, y) in rows.iter_mut().zip([7, 9, 11, 13, 15]) {
                for x in [9, 12, 14] {
                    let [r, g, b, a] = pixel(sample(x), sample(y));
                    assert_eq!(a, 255);
                    let bright = r >= 240 && g >= 225 && b >= 190;
                    assert!(bright || r.max(g).max(b) <= 80);
                    *row = (*row << 1) | u8::from(bright);
                }
            }
            assert_eq!(
                rows,
                waypoint_digit((key - WAYPOINT + 1) as usize),
                "{key} at {size}px"
            );
        }
    }
}
