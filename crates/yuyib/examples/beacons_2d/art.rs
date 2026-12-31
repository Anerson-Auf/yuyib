//! An original pixel atlas. All painting runs once at startup.

#[path = "art/figures.rs"]
mod figures;
#[path = "art/ground.rs"]
mod ground;
#[path = "art/waypoints.rs"]
mod waypoints;
pub use waypoints::waypoint_digit;

pub const TILE: u32 = 24;
pub const SIDE: u32 = 8;
pub const EDGE: u32 = TILE * SIDE;
pub const WATER: u32 = 16;
pub const GRASS: u32 = 32;
pub const MIST: u32 = 36;
pub const PINE: u32 = 40;
pub const STONE: u32 = 41;
pub const TOWER: u32 = 42;
pub const HERO: u32 = 44;
pub const GLOW: u32 = 47;
pub const DOT: u32 = 48;
pub const DESTINATION: u32 = 49;
pub const HOVER: u32 = 50;
pub const SHADOW: u32 = 51;
pub const BRIDGE: u32 = 52;
pub const STAR: u32 = 53;
pub const HAZE: u32 = 54;
pub const RAISED: u32 = 55;
pub const CHEVRON: u32 = 56;
pub const COURSE: u32 = 57;
pub const COURSE_HOVER: u32 = 58;
pub const WAYPOINT: u32 = 59;
pub const LAST: u32 = WAYPOINT + 3;
pub const SKY: [u32; 2] = [144, 48];

struct Canvas {
    w: i32,
    h: i32,
    pixels: Vec<u8>,
}

impl Canvas {
    fn new([w, h]: [u32; 2]) -> Self {
        Self {
            w: w as i32,
            h: h as i32,
            pixels: vec![0; (w * h * 4) as usize],
        }
    }

    fn ink(&mut self, x: i32, y: i32, color: u32, alpha: u8) {
        if (0..self.w).contains(&x) && (0..self.h).contains(&y) {
            let at = (4 * (y * self.w + x)) as usize;
            let [_, r, g, b] = color.to_be_bytes();
            self.pixels[at..at + 4].copy_from_slice(&[r, g, b, alpha]);
        }
    }

    fn dot(&mut self, x: i32, y: i32, color: u32) {
        self.ink(x, y, color, 255);
    }

    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32) {
        for j in y..y + h {
            for i in x..x + w {
                self.dot(i, j, color);
            }
        }
    }

    fn disc(&mut self, x: i32, y: i32, a: i32, b: i32, color: u32) {
        for j in -b..=b {
            for i in -a..=a {
                if (b * i).pow(2) + (a * j).pow(2) <= (a * b).pow(2) {
                    self.dot(x + i, y + j, color);
                }
            }
        }
    }
}

pub fn atlas() -> Vec<u8> {
    let mut image = Canvas::new([EDGE; 2]);
    for key in 0..=LAST {
        let mut tile = Canvas::new([TILE; 2]);
        match key {
            0..PINE | BRIDGE => ground::paint(&mut tile, key),
            WAYPOINT..=LAST => {
                waypoints::paint(&mut tile, waypoint_digit((key - WAYPOINT + 1) as usize));
            }
            _ => figures::paint(&mut tile, key),
        }
        let start = (key / SIDE * TILE * EDGE + key % SIDE * TILE) as usize * 4;
        let (lines, rest) = tile.pixels.as_chunks::<{ TILE as usize * 4 }>();
        debug_assert!(rest.is_empty());
        for (row, line) in lines.iter().enumerate() {
            let at = start + row * EDGE as usize * 4;
            image.pixels[at..at + line.len()].copy_from_slice(line);
        }
    }
    image.pixels
}

pub fn sunset() -> Vec<u8> {
    let mut c = Canvas::new(SKY);
    for (i, color) in [
        0x12263d, 0x203858, 0x33557b, 0x716483, 0xba747d, 0xf39274, 0xffbb79,
    ]
    .into_iter()
    .enumerate()
    {
        c.rect(0, i as i32 * 5, 144, 5, color);
    }
    for (x, y) in [
        (7, 6),
        (26, 4),
        (40, 12),
        (64, 3),
        (81, 7),
        (124, 11),
        (138, 4),
    ] {
        c.dot(x, y, 0xffdeb0);
    }
    c.disc(98, 26, 10, 10, 0xffcf82);
    c.disc(98, 26, 8, 8, 0xffeeac);
    c.rect(53, 21, 41, 1, 0xfba274);
    c.rect(102, 25, 26, 1, 0xffb779);
    c.rect(9, 17, 28, 1, 0xaf798e);
    for (x, y, w) in [(28, 29, 25), (48, 31, 20), (76, 34, 10), (133, 28, 21)] {
        c.disc(x, y, w, 5, 0x4c5973);
    }
    c.rect(0, 32, 144, 16, 0x1d5266);
    c.rect(0, 32, 144, 1, 0x66ada4);
    for i in 0..10 {
        c.rect(
            88 + i + (i * 3 % 5),
            33 + i,
            19 - i * 2,
            1,
            if i % 2 == 0 { 0xffb873 } else { 0xae7875 },
        );
        c.rect((i * 37) % 120, 34 + i, 7, 1, 0x388290);
    }
    c.disc(0, 45, 43, 14, 0x0c2435);
    c.disc(126, 47, 26, 12, 0x0b2435);
    c.rect(0, 46, 144, 2, 0x0b2435);
    for x in [7, 15, 20, 27, 34, 49, 131, 136, 142] {
        let tall = 10 + x * 7 % 13;
        for i in 0..tall {
            c.rect(x - i / 4, 41 - tall + i, 1 + 2 * (i / 4), 1, 0x0b2435);
        }
    }
    figures::tower(&mut c, 116, 36, true);
    for (x, y) in [(64, 17), (72, 13), (79, 17)] {
        for (dx, dy) in [(-2, -1), (-1, -1), (0, 0), (1, -1), (2, -1)] {
            c.dot(x + dx, y + dy, 0x11283f);
        }
    }
    c.pixels
}

#[test]
fn course_markers_keep_the_east_tip_and_gain_a_mint_tail_on_hover() {
    let image = atlas();
    assert_eq!(image.len(), 192 * 192 * 4);
    let pixel = |key: u32, x: u32, y: u32| -> [u8; 4] {
        let col = key % SIDE * TILE + x;
        let row = key / SIDE * TILE + y;
        let at = ((row * EDGE + col) * 4) as usize;
        image[at..at + 4].try_into().unwrap()
    };
    for key in [COURSE, COURSE_HOVER] {
        for i in 0..TILE {
            for (x, y) in [(0, i), (TILE - 1, i), (i, 0), (i, TILE - 1)] {
                assert_eq!(pixel(key, x, y)[3], 0);
            }
        }
        for y in [11, 12] {
            let [red, green, blue, alpha] = pixel(key, 18, y);
            assert!(red > 220 && green > 180 && blue < green && alpha == 255);
            let [red, _, blue, alpha] = pixel(key, 21, y);
            assert!(red < blue && blue < 110 && alpha == 255);
            assert_eq!(pixel(key, 3, y)[3], 0);
        }
    }
    assert!((0..10).any(|x| {
        let [red, green, blue, alpha] = pixel(COURSE_HOVER, x, 11);
        alpha == 255 && green > red && blue > red && green > 200 && pixel(COURSE, x, 11)[3] == 0
    }));
}
