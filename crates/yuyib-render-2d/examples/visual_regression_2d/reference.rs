//! Эталон в целых координатах тайлов и f64. Не вызывает рендерер и WGSL.

use super::{Result, scene::Shot};

const CLEAR: [u8; 4] = [4, 6, 11, 255];
const OVERLAY: [u8; 4] = [254, 218, 48, 255];
const TOLERANCE: u8 = 2;

fn over(dst: [u8; 3], src: [u8; 3], alpha: u32) -> [u8; 3] {
    std::array::from_fn(|i| {
        ((u32::from(src[i]) * alpha + u32::from(dst[i]) * (255 - alpha) + 127) / 255) as u8
    })
}

fn surface(x: i32, y: i32) -> [u8; 3] {
    if (128..160).contains(&x) && (-64..64).contains(&y) {
        return [46, 49, 74];
    }
    let mut color = if (x.div_euclid(64) + y.div_euclid(48)).rem_euclid(2) == 0 {
        [148, 166, 188]
    } else {
        [96, 114, 132]
    };
    // Узоры повторяются с периодом три тайла независимо по обеим осям.
    let u = (x - 64).rem_euclid(192);
    let v = (y - 48).rem_euclid(144);
    if (6..38).contains(&u) && (6..34).contains(&v) {
        color = over(color, [16, 185, 255], 128);
    }
    if (18..44).contains(&u) && (16..40).contains(&v) {
        color = over(color, [255, 72, 12], 160);
    }
    if (46..54).contains(&u) && (12..36).contains(&v) {
        color = if v < 24 { [255, 0, 0] } else { [0, 255, 255] };
    }
    color
}

fn weight(x: f64, y: f64, radius: f64) -> f64 {
    let squared = x * x + y * y;
    if squared >= radius * radius {
        return 0.0;
    }
    let t = squared.sqrt() / radius;
    (1.0 - t).powi(2) * (1.0 + 2.0 * t)
}

fn expected(shot: Shot, x: u32, y: u32) -> [u8; 4] {
    let [width, height] = shot.size;
    if (18..102).contains(&x) && (12..36).contains(&y) {
        return OVERLAY;
    }
    if !(41..width - 59).contains(&x) || !(29..height - 35).contains(&y) {
        return CLEAR;
    }
    let world = |pixel, span, center| {
        (f64::from(pixel) + 0.5 - f64::from(span) / 2.0) / f64::from(shot.zoom) + f64::from(center)
    };
    let x = world(x, width, shot.center[0]);
    let y = world(y, height, shot.center[1]);
    let base = surface(x.floor() as i32, y.floor() as i32);
    // Луч из начала координат пересекает стену на x = 128 при |y / x| <= 1/2.
    // Два других источника до стены не достают.
    let warm = if x >= 128.0 && 2.0 * y.abs() <= x {
        0.0
    } else {
        weight(x, y, 480.0)
    };
    let blue = weight(x + 288.0, y - 144.0, 352.0);
    let green = weight(x - 1192.0, y + 144.0, 256.0);
    let light = [
        0.16 + 0.85 * warm + 0.08 * blue + 0.55 * green,
        0.20 + 0.42 * warm + 0.48 * blue + 0.90 * green,
        0.25 + 0.12 * warm + 0.95 * blue + 0.24 * green,
    ];
    let channel = |i: usize| (f64::from(base[i]) * light[i].min(1.0)).round() as u8;
    [channel(0), channel(1), channel(2), 255]
}

#[derive(Default, Debug)]
pub struct Diff {
    pub bad: usize,
    pub leaks: usize,
    pub max_delta: u8,
    first: Option<(u32, u32, [u8; 4], [u8; 4])>,
}

impl Diff {
    fn check(&mut self, x: u32, y: u32, want: [u8; 4], got: [u8; 4]) {
        let delta = want
            .into_iter()
            .zip(got)
            .map(|(a, b)| a.abs_diff(b))
            .max()
            .unwrap();
        self.max_delta = self.max_delta.max(delta);
        let tolerance = if want == CLEAR || want == OVERLAY {
            0
        } else {
            TOLERANCE
        };
        if delta > tolerance || want[3] != got[3] {
            self.first.get_or_insert((x, y, want, got));
            self.bad += 1;
            self.leaks += usize::from(want == CLEAR);
        }
    }

    pub fn require_match(&self, name: &str) -> Result<()> {
        if self.bad != 0 {
            return Err(format!(
                "{name} RGB tolerance {TOLERANCE}, strict alpha and border, {self:?}"
            )
            .into());
        }
        Ok(())
    }
}

pub fn compare(shot: Shot, pixels: &[u8]) -> Result<Diff> {
    let [w, h] = shot.size;
    let length = w as usize * h as usize * 4;
    if pixels.len() != length {
        return Err(format!(
            "{} expected {length} RGBA8 bytes, got {}",
            shot.name,
            pixels.len()
        )
        .into());
    }
    let mut diff = Diff::default();
    for (i, &got) in pixels.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (i as u32 % w, i as u32 / w);
        diff.check(x, y, expected(shot, x, y), got);
    }
    Ok(diff)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::HOME;

    #[test]
    fn reference_distinguishes_alpha_rotated_uv_and_shadow() {
        assert_eq!(surface(84, 68), [191, 111, 90]);
        assert_eq!(surface(114, 64), [255, 0, 0]);
        assert_eq!(surface(114, 80), [0, 255, 255]);
        assert_eq!(surface(-78, -64), [0, 255, 255]);
        assert_eq!(expected(HOME, 1200, 556), [15, 23, 33, 255]);
        assert_eq!(expected(HOME, 40, 100), CLEAR);
        assert_ne!(expected(HOME, 41, 100), CLEAR);
        assert_eq!(expected(HOME, 18, 12), OVERLAY);
    }

    #[test]
    fn two_steps_allowed_only_in_world_rgb() {
        let mut diff = Diff::default();
        let base = [16, 20, 32, 255];
        diff.check(0, 0, base, [18, 18, 32, 255]);
        assert!(diff.require_match("ok").is_ok());
        diff.check(1, 0, base, [19, 20, 32, 255]);
        diff.check(2, 0, base, [16, 20, 32, 254]);
        diff.check(3, 0, CLEAR, [5, 6, 11, 255]);
        diff.check(4, 0, OVERLAY, [254, 218, 47, 255]);
        assert!(diff.require_match("bad").is_err());
        assert_eq!((diff.bad, diff.leaks, diff.max_delta), (4, 1, 3));
        assert!(compare(HOME, &[0; 4]).is_err());
    }
}
