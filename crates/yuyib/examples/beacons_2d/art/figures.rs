use super::{
    CHEVRON, COURSE, COURSE_HOVER, Canvas, DESTINATION, DOT, GLOW, HAZE, HERO, HOVER, PINE, RAISED,
    SHADOW, STAR, STONE, TOWER,
};

pub(super) fn paint(c: &mut Canvas, key: u32) {
    match key {
        COURSE | COURSE_HOVER => course(c, key == COURSE_HOVER),
        CHEVRON => {
            for i in -7_i32..=7 {
                let x = 14 - i.abs();
                c.rect(x - 3, i + 3 + 7, 9, 5, 0x103347);
            }
            for i in -7_i32..=7 {
                c.rect(13 - i.abs(), 12 + i, 5, 1, 0x85ffdc);
            }
        }
        HAZE => {
            for x in 0..24 {
                for y in 0..21 {
                    let band = (y + (x / 4) % 2) / 2;
                    c.ink(x, y, 0x14283e, (221 - (band * 23)).max(0) as u8);
                }
            }
        }
        RAISED => {
            // The gap shows open water between two hazard-striped beams.
            super::ground::paint(c, super::WATER);
            for x in [0, 19] {
                c.rect(x, 1, 5, 21, 0x2d303d);
                for y in 2..21 {
                    let ink = if y % 6 < 3 { 0xffdf8d } else { 0xe0543b };
                    c.rect(x + 1, y, 3, 1, ink);
                }
            }
            for i in 0..10 {
                c.rect(6 + i, 6 + i, 2, 2, 0xff8060);
                c.rect(15 - i, 6 + i, 2, 2, 0xff8060);
            }
        }
        PINE => {
            c.rect(10, 15, 4, 8, 0x293d39);
            c.rect(11, 14, 1, 7, 0xa06442);
            for (top, width) in [(7, 9), (4, 7), (1, 5)] {
                for j in 0..=width {
                    let x = 12 - j;
                    let y = top + j;
                    c.rect(x, y + 1, j * 2 + 1, 3, 0x153f42);
                    c.rect(x, y, j * 2 + 1, 2, 0x1c5950);
                    c.rect(x, y, j + 1, 2, 0x287a59);
                    c.rect(x, y, 2, 1, 0x61aa58);
                    if j % 3 == 0 {
                        c.rect(11, y, 3, 1, 0x35865b);
                        c.dot(10, y + 1, 0x86bd57);
                    }
                }
            }
        }
        STONE => {
            c.disc(12, 15, 10, 7, 0x253e4a);
            c.disc(12, 13, 9, 7, 0x546a74);
            c.disc(9, 12, 6, 6, 0x849790);
            c.disc(11, 9, 5, 3, 0xa5ad91);
            c.rect(8, 7, 6, 1, 0xd4c893);
            c.disc(17, 18, 5, 4, 0x354c56);
            c.disc(16, 16, 4, 3, 0x798986);
            c.rect(14, 14, 4, 1, 0xacb892);
        }
        TOWER | 43 => tower(c, 12, 22, key != TOWER),
        HERO..GLOW => traveler(c, key - HERO),
        GLOW | SHADOW => {
            for y in 0..24 {
                for x in 0..24 {
                    let r = ((x as f32 - 11.5).powi(2) + (y as f32 - 11.5).powi(2)).sqrt() / 12.0;
                    if key == GLOW {
                        c.ink(x, y, 0xffcb58, (195. * (1. - r).max(0.).powi(2)) as u8);
                    } else if r < 0.92 {
                        c.ink(x, y, 0x13353a, 110);
                    }
                }
            }
        }
        DOT => {
            c.disc(12, 12, 11, 11, 0x3e5549);
            c.disc(12, 11, 8, 8, 0xffee9e);
        }
        DESTINATION => {
            for r in 0_i32..10 {
                for x in [2 + r, 21 - r] {
                    for y in [11 - r, 12 + r] {
                        c.rect(x - 1, y - 1, 4, 4, 0x68422b);
                    }
                }
            }
            for r in 0..10 {
                for x in [2 + r, 21 - r] {
                    for y in [11 - r, 12 + r] {
                        c.rect(x, y, 2, 2, 0xffed85);
                    }
                }
            }
        }
        HOVER => {
            for x in [0, 18] {
                for y in [0, 18] {
                    c.rect(x, y * 22 / 18, 6, 2, 0xffffff);
                    c.rect(x * 22 / 18, y, 2, 6, 0xffffff);
                }
            }
        }
        STAR => {
            for i in -10_i32..=10 {
                let w = 9 / (i.abs() + 1);
                c.rect(12 - w, 12 + i, 1 + w * 2, 1, 0xffe691);
            }
            c.disc(12, 12, 2, 2, 0xfff9d4);
        }
        _ => unreachable!(),
    }
}

// Face +X with the ridge between rows 11 and 12 so rotation keeps the tip
// on the bearing. The hover chevron fits inside the notch behind the point.
fn course(c: &mut Canvas, hover: bool) {
    let navy = 0x10263d;
    let gold = 0xffdf73;
    let glint = 0xfff8c5;
    for d in 0..7 {
        for y in [11 - d, 12 + d] {
            c.rect(9 - d, y - 1, 12 - d, 3, navy);
            if hover && d < 4 {
                c.rect(5 - d, y - 1, 4, 3, navy);
            }
        }
    }
    c.rect(21, 11, 1, 2, navy);

    for d in 0..7 {
        let back = 10 - d;
        let bevel = 19 - 2 * d;
        c.rect(back, 11 - d, 11 - d, 1, gold);
        c.rect(back, 12 + d, 11 - d, 1, 0xffaf39);
        c.rect(bevel, 11 - d, 2, 1, glint);
        c.rect(bevel, 12 + d, 2, 1, 0xffd25c);
        c.dot(back, 11 - d, 0xf3a637);
        c.dot(back, 12 + d, 0xc36a2b);
        if hover && d < 4 {
            c.rect(6 - d, 11 - d, 2, 1, 0xb3ffe2);
            c.rect(6 - d, 12 + d, 2, 1, 0x54dfc5);
        }
    }
    c.rect(11, 11, 10, 1, glint);
    c.rect(11, 12, 10, 1, gold);
}

pub(super) fn tower(c: &mut Canvas, x: i32, y: i32, lit: bool) {
    let edge = 0x182b3c;
    c.rect(x - 7, y - 1, 15, 2, edge);
    c.rect(x - 6, y - 2, 13, 2, 0x657377);
    for i in 0..13 {
        let w = 3 + i / 5;
        let stripe = (4..=6).contains(&i);
        c.rect(x - w, y - 15 + i, 2 * w + 1, 1, edge);
        c.rect(
            x - w + 1,
            y - 15 + i,
            2 * w - 1,
            1,
            if stripe { 0xa44339 } else { 0xa5b7ad },
        );
        c.rect(
            x - w + 1,
            y - 15 + i,
            w,
            1,
            if stripe { 0xee6246 } else { 0xffe1ad },
        );
    }
    c.rect(x - 1, y - 6, 3, 4, edge);
    c.dot(x - 1, y - 10, edge);
    c.rect(x - 5, y - 15, 11, 2, edge);
    c.rect(x - 3, y - 20, 7, 5, edge);
    c.rect(x - 2, y - 19, 5, 4, if lit { 0xffbb39 } else { 0x4c7e93 });
    c.rect(x - 1, y - 19, 2, 3, if lit { 0xfffcd7 } else { 0x9fe5e0 });
    c.rect(x - 4, y - 20, 9, 1, edge);
    c.rect(x - 3, y - 21, 7, 1, 0xc34031);
    c.rect(x - 1, y - 22, 3, 1, 0xff9d51);
    if lit {
        for j in 0..3 {
            c.rect(x - 10, y - 19 + j, 5, 1, 0xffd966);
            c.rect(x + 6, y - 19 + j, 5, 1, 0xffd966);
        }
    }
}

fn traveler(c: &mut Canvas, frame: u32) {
    let ink = 0x1b2537;
    // Boots, brass flask, coat, scarf and a rain hood.
    let stride = i32::from(frame > 0);
    c.rect(8 - stride, 18, 4, 4, ink);
    c.rect(13 + stride, 18, 4, 4, ink);
    c.rect(8 - stride, 20, 2, 1, 0x84554b);
    c.rect(13 + stride, 20, 2, 1, 0x84554b);
    c.disc(12, 15, 7, 5, ink);
    c.disc(12, 15, 5, 4, 0xb44432);
    c.rect(9, 14, 4, 4, 0xec6b2e);
    c.dot(13, 16, 0xffcf61);
    c.rect(6, 15, 2, 2, 0xffba70);
    c.rect(17, 15, 2, 2, 0xffba70);
    let wave = if frame == 2 { 1 } else { 0 };
    c.rect(1, 11 + wave, 9, 3, 0x1c565b);
    c.rect(1, 10 + wave, 8, 2, 0x67fff1);
    c.dot(0, 9 + wave, 0x99ffce);
    c.disc(12, 8, 8, 7, ink);
    c.disc(12, 8, 7, 6, 0xe66626);
    c.disc(11, 7, 6, 5, 0xffae33);
    c.rect(9, 3, 5, 1, 0xffe786);
    c.disc(13, 9, 5, 4, 0x9e3a34);
    c.disc(13, 10, 5, 3, ink);
    for x in [11, 15] {
        c.rect(x, 9, 1, 2, 0xfff2ba);
    }
    c.rect(9, 13, 8, 2, 0x198c90);
    c.rect(9, 13, 6, 1, 0x72fff1);
}
