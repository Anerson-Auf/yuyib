use super::{BRIDGE, Canvas, GRASS, MIST, WATER};
use crate::terrain::seed;

pub(super) fn paint(c: &mut Canvas, key: u32) {
    match key {
        0..WATER => trail(c, key),
        WATER..GRASS => sea(c, key - WATER),
        GRASS..MIST => grass(c, key),
        BRIDGE => {
            sea(c, 0);
            c.rect(0, 5, 24, 16, 0x173f4a);
            for x in (0..24).step_by(4) {
                c.rect(x, 4, 4, 15, 0x513b36);
                c.rect(x, 5, 3, 13, if x % 8 == 0 { 0xb26e49 } else { 0xca8654 });
                c.rect(x, 6, 1, 7, 0xe6a060);
                c.dot(x + 1, 7, 0x684239);
            }
            for y in [4, 17] {
                c.rect(0, y, 24, 1, 0x713e30);
                c.rect(0, y - 1, 24, 1, 0xe0a766);
                for x in [1, 13] {
                    c.rect(x, y - 2, 3, 4, 0x503435);
                    c.rect(x, y - 2, 3, 2, 0xf6c482);
                }
            }
        }
        _ => {
            c.rect(0, 0, 24, 24, 0x14283e);
            for k in 0..4 {
                let x = (k * 11 + key as i32 * 7) % 23;
                let y = (k * 5 + key as i32 * 17) % 23;
                c.rect(x, y, 5, 1, 0x192f47);
                c.rect(x + 2, y - 1, 2, 1, 0x1d344c);
            }
            if key == MIST {
                c.dot(9, 12, 0x3e5768);
            }
        }
    }
}

fn grass(c: &mut Canvas, key: u32) {
    c.rect(0, 0, 24, 24, 0x529565);
    for k in 0..17 {
        let n = seed([k + 1, key + 17]);
        let x = (n % 24) as i32;
        let y = (n / 24 % 24) as i32;
        if k < 6 {
            c.disc(x, y, 4, 2, if k % 2 == 0 { 0x599a67 } else { 0x4c9062 });
        } else {
            c.rect(x, y, 2, 1, 0x397d5c);
            c.dot(x - 1, y - 1, 0x8dbd64);
            c.dot(x + 1, y - 1, 0x78b161);
        }
    }
    if key == GRASS + 1 {
        for (x, y) in [(7, 14), (11, 12), (15, 17)] {
            c.rect(x, y, 2, 3, 0x296852);
            c.rect(x - 1, y - 1, 3, 1, 0xffd070);
            c.dot(x, y - 2, 0xffec9e);
        }
    }
}

// Bit order: north, east, south, west. Extend each path to its neighbours.
fn trail(c: &mut Canvas, mask: u32) {
    grass(c, mask);
    for y in 0_i32..24 {
        for x in 0_i32..24 {
            let dx = x - 12;
            let dy = y - 12;
            let mut distance = dx.abs() + dy.abs();
            for (i, (along, across)) in [(-dy, dx), (dx, dy), (dy, dx), (-dx, dy)]
                .into_iter()
                .enumerate()
            {
                if along >= 0 && mask & (1 << i) != 0 {
                    distance = distance.min(across.abs());
                }
            }
            let noise = seed([(x / 2) as u32, y as u32]);
            let edge = (noise % 3) as i32;
            let color = match distance + edge {
                0..=5 => {
                    if noise.is_multiple_of(9) {
                        0xe6c37c
                    } else {
                        0xd4ac70
                    }
                }
                6..=7 => 0xbc9867,
                8 => 0x8f9458,
                _ => continue,
            };
            c.dot(x, y, color);
        }
    }
    for (x, y) in [(8, 8), (13, 15), (10, 12)] {
        c.rect(x, y, 3, 1, 0xae845e);
        c.rect(x, y - 1, 2, 1, 0xf1ce8a);
    }
}

fn sea(c: &mut Canvas, shores: u32) {
    c.rect(0, 0, 24, 24, 0x236f88);
    for y in 0..24 {
        for x in 0..24 {
            let d = [y, 23 - x, 23 - y, x]
                .into_iter()
                .enumerate()
                .filter(|(i, _)| shores & (1 << i) != 0)
                .map(|(_, d)| d)
                .min()
                .unwrap_or(24);
            let d = d + seed([x / 3, y / 2]) % 2;
            let color = match d {
                0..=1 => 0x80b77b,
                2..=3 => 0xe7be82,
                4 => 0xa2e6d5,
                5..=7 => 0x51b9ae,
                8..=10 => 0x2995a3,
                11..=14 => 0x217e94,
                _ => continue,
            };
            c.dot(x as i32, y as i32, color);
        }
    }
    for (x, y) in [(8, 10), (14, 16), (10, 18)] {
        c.rect(x, y, 3, 1, 0x4799a9);
        c.dot(x + 3, y - 1, 0x5fadb7);
    }
}
