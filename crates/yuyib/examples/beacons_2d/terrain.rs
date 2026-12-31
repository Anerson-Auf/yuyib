//! Both the scene and the chart sample this small, deterministic island.

pub type Cell = [u32; 2];
pub const GRID: Cell = [42, 28];
pub const START: Cell = [15, 14];
pub const DRAWBRIDGE: Cell = [21, 14];
pub const LIGHTS: [Cell; 3] = [[8, 7], [33, 7], [28, 21]];
pub const NAMES: [&str; 3] = ["Сосновый мыс", "Лисья бухта", "Тихая заводь"];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tile {
    Sea,
    Grass,
    Pine,
    Rock,
    Trail,
    Bridge,
}

impl Tile {
    pub fn path(self) -> bool {
        matches!(self, Self::Trail | Self::Bridge)
    }

    pub fn opaque(self) -> bool {
        matches!(self, Self::Pine | Self::Rock)
    }

    pub fn solid(self) -> bool {
        self == Self::Sea || self.opaque()
    }
}

pub fn cells() -> impl Iterator<Item = Cell> {
    (0..GRID[1]).flat_map(|y| (0..GRID[0]).map(move |x| [x, y]))
}

pub fn index([x, y]: Cell) -> usize {
    (y * GRID[0] + x) as usize
}

pub fn center([x, y]: Cell) -> [f32; 2] {
    [x as f32 + 0.5, y as f32 + 0.5]
}

pub fn seed([x, y]: Cell) -> u32 {
    let n = x.wrapping_mul(40503) ^ y.wrapping_mul(171317);
    let n = (n ^ (n >> 15)).wrapping_mul(0x7feb_352d);
    n ^ (n >> 16)
}

pub fn island([x, y]: Cell) -> Tile {
    use Tile::*;
    let river = match y {
        0..=4 | 15..=16 => 21,
        5..=6 | 12..=14 => 20,
        7..=11 => 19,
        17..=20 => 22,
        21..=22 => 21,
        23..=24 => 20,
        _ => 19,
    };
    let path = (matches!(y, 7 | 14 | 21) && (8..=33).contains(&x))
        || (matches!(x, 8 | 15 | 28 | 33) && (7..=21).contains(&y));
    if (river..river + 3).contains(&x) {
        return if path { Bridge } else { Sea };
    }
    if path {
        return Trail;
    }
    let roll = seed([x, y]);
    let inside = |a: u32, b: u32, radius: u32| {
        x.abs_diff(a).pow(2) + y.abs_diff(b).pow(2) < radius.pow(2) + roll % 14
    };
    if !(2..=39).contains(&x)
        || !(2..=25).contains(&y)
        || !(inside(11, 12, 10) || inside(15, 17, 10) || inside(30, 11, 10) || inside(29, 18, 9))
    {
        return Sea;
    }

    let near_light = LIGHTS
        .iter()
        .any(|[a, b]| a.abs_diff(x) <= 1 && b.abs_diff(y) <= 1);
    if near_light || x.abs_diff(START[0]) + y.abs_diff(START[1]) <= 2 {
        return Grass;
    }
    let grove = inside(11, 10, 2) || inside(29, 12, 2) || inside(25, 19, 2) || inside(13, 19, 2);
    match roll % 100 {
        0..=8 => Pine,
        9..=12 => Rock,
        13..=62 if grove => Pine,
        _ => Grass,
    }
}
