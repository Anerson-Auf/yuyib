//! Независимый эталон. Клетки узора кратны степени двойки. После первого
//! смешивания поровну остаётся один цвет вплоть до последнего мипа.

use yuyib_2d::TextureColorSpace;

use super::{Cell, HEIGHT, SIDE, WIDTH};

type ByteColor = [u8; 4];
type Color = [f64; 4];

pub const LAYERS: u32 = 8;
const PAIRS: [[ByteColor; 2]; LAYERS as usize] = [
    [[12, 58, 66, 255], [66, 226, 198, 255]],
    [[112, 42, 29, 255], [255, 164, 68, 255]],
    [[11, 33, 85, 255], [97, 158, 255, 255]],
    [[74, 19, 58, 255], [244, 117, 168, 255]],
    [[46, 60, 12, 255], [194, 222, 90, 255]],
    [[96, 51, 22, 255], [255, 230, 148, 255]],
    [[36, 20, 72, 255], [194, 135, 250, 96]],
    [[36, 214, 48, 0], [238, 60, 55, 255]],
];

fn texel(layer: u32, x: u32, y: u32) -> ByteColor {
    let block = 1 << (layer % 4);
    let cell = match layer {
        4 | 6 => x / block,
        5 | 7 => y / block,
        _ => (x / block) ^ (y / block),
    };
    PAIRS[layer as usize][(cell & 1) as usize]
}

pub fn tile(layer: u32) -> Vec<u8> {
    (0..SIDE)
        .flat_map(|y| (0..SIDE).flat_map(move |x| texel(layer, x, y)))
        .collect()
}

fn decode(pixel: ByteColor, space: TextureColorSpace) -> Color {
    let mut values = pixel.map(|byte| f64::from(byte) / 255.0);
    if space == TextureColorSpace::Srgb {
        for v in &mut values[..3] {
            *v = if *v <= 0.04045 {
                *v / 12.92
            } else {
                ((*v + 0.055) / 1.055).powf(2.4)
            };
        }
    }
    values
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "округление каналов UNORM8 в пределах 0..=255"
)]
fn encode(pixel: Color, space: TextureColorSpace) -> ByteColor {
    let mut values = pixel;
    if space == TextureColorSpace::Srgb {
        for v in &mut values[..3] {
            *v = if *v <= 0.003_130_8 {
                *v * 12.92
            } else {
                1.055 * v.powf(1.0 / 2.4) - 0.055
            };
        }
    }
    values.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
}

pub fn preview(pixels: &mut [u8]) {
    for color in pixels.as_chunks_mut::<4>().0 {
        *color = encode(
            decode(*color, TextureColorSpace::Linear),
            TextureColorSpace::Srgb,
        );
    }
}

fn average(layer: u32, space: TextureColorSpace) -> Color {
    let [a, b] = PAIRS[layer as usize].map(|p| decode(p, space));
    let mut mixed = [0.0; 4];
    for c in 0..3 {
        mixed[c] = (a[c] * a[3] + b[c] * b[3]) / (a[3] + b[3]);
    }
    mixed[3] = a[3].midpoint(b[3]);
    decode(encode(mixed, space), space)
}

fn mix(a: Color, b: Color, t: f64) -> Color {
    std::array::from_fn(|c| a[c] + (b[c] - a[c]) * t)
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "целая часть проверенной координаты или LOD"
)]
fn index(value: f64) -> u32 {
    assert!((0.0..f64::from(SIDE)).contains(&value));
    value as u32
}

fn filtered(layer: u32, level: u32, [u, v]: [f64; 2], space: TextureColorSpace) -> Color {
    if level > layer % 4 {
        return average(layer, space);
    }
    let size = SIDE >> level;
    let [x, y] = [u, v].map(|s| (s * f64::from(size) - 0.5).clamp(0.0, f64::from(size - 1)));
    let fetch = |x: f64, y: f64| {
        let color = texel(layer, index(x) << level, index(y) << level);
        if color[3] == 0 && level > 0 {
            [0.0; 4]
        } else {
            decode(color, space)
        }
    };
    let row = |y| mix(fetch(x.floor(), y), fetch(x.ceil(), y), x.fract());
    mix(row(y.floor()), row(y.ceil()), y.fract())
}

pub fn image(cells: &[Cell], space: TextureColorSpace) -> Vec<ByteColor> {
    let mut out = vec![[0; 4]; (WIDTH * HEIGHT) as usize];
    let mut covered = vec![false; out.len()];
    for &Cell {
        x,
        y,
        side,
        layer,
        lod,
    } in cells
    {
        let level = if lod < 0.0 {
            (f64::from(SIDE) / f64::from(side)).log2().max(0.0)
        } else {
            f64::from(lod)
        };
        for dy in 0..side {
            for dx in 0..side {
                let i = ((y + dy) * WIDTH + x + dx) as usize;
                assert!(!covered[i]);
                covered[i] = true;
                let uv = [dx, dy].map(|d| (f64::from(d) + 0.5) / f64::from(side));
                let sample = if x < WIDTH / 2 {
                    let [tx, ty] = uv.map(|s| index(s * f64::from(SIDE)));
                    decode(texel(layer, tx, ty), space)
                } else {
                    let a = filtered(layer, index(level.floor()), uv, space);
                    let b = filtered(layer, index(level.ceil()), uv, space);
                    mix(a, b, level.fract())
                };
                out[i] = encode(sample, TextureColorSpace::Linear);
            }
        }
    }
    assert!(covered.into_iter().all(|v| v));
    out
}

#[derive(Default, Debug)]
pub struct Diff {
    pub nearest_rgb: u8,
    pub filtered_rgb: u8,
    pub max_alpha: u8,
    pub bad: usize,
    pub first: Option<(usize, usize, ByteColor, ByteColor)>,
}

pub fn compare(expected: &[ByteColor], pixels: &[u8], space: TextureColorSpace) -> Diff {
    assert_eq!(pixels.len(), expected.len() * 4);
    let mut diff = Diff::default();
    for (i, (&a, &b)) in expected.iter().zip(pixels.as_chunks::<4>().0).enumerate() {
        let x = i % WIDTH as usize;
        let y = i / WIDTH as usize;
        let rgb = (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap();
        let alpha = a[3].abs_diff(b[3]);
        let nearest = x < WIDTH as usize / 2;
        let tolerance = match (nearest, space) {
            (true, TextureColorSpace::Linear) => 0,
            (true, TextureColorSpace::Srgb) => 1,
            _ => 2,
        };
        if nearest {
            diff.nearest_rgb = diff.nearest_rgb.max(rgb);
        } else {
            diff.filtered_rgb = diff.filtered_rgb.max(rgb);
        }
        diff.max_alpha = diff.max_alpha.max(alpha);
        if rgb > tolerance || alpha > u8::from(!nearest) {
            diff.bad += 1;
            diff.first.get_or_insert((x, y, a, b));
        }
    }
    diff
}
