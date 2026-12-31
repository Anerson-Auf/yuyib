//! Один набор регионов для двух способов размещения на GPU и независимой проверки пикселей.

use wgpu::util::{DeviceExt, TextureDataOrder};
use yuyib_2d::{PixelPoint, Texture, TextureHandle, TextureRegion, TextureSize};
use yuyib_assets::Assets;
use yuyib_ecs::prelude::{Entity, World};
use yuyib_game_2d::{
    Game2dScene, Sprite2d, TileCollision2d, TileFlip2d, TileLevel2d, TileLevels2d, TileMap2d,
    TileQueryCache2d, TileStamp2d,
};
use yuyib_image::{DecodePolicy, DecodedImage, decode_bytes, encode_png_rgba8};
use yuyib_render::{RenderFrame, wgpu};

use super::Result;

const SIDE: u32 = 1024;
const LAYERS: u32 = 16;
const TEXELS: u32 = 8;

fn color(layer: u32, quadrant: u32) -> [u8; 4] {
    [
        48 + (layer % 4) as u8 * 56,
        32 + (layer / 4) as u8 * 56,
        40 + quadrant as u8 * 64,
        if layer == 3 { 128 } else { 255 },
    ]
}

fn image(layer: u32) -> Result<DecodedImage> {
    let mut pixels = Vec::new();
    for y in 0..TEXELS {
        for x in 0..TEXELS {
            pixels.extend(color(layer, x / 4 + 2 * (y / 4)));
        }
    }
    let png = encode_png_rgba8(TEXELS, TEXELS, &pixels)?;
    Ok(decode_bytes(&png, DecodePolicy::default())?)
}

pub struct Tiles {
    pub handles: Vec<TextureHandle>,
    pub images: Vec<DecodedImage>,
}

impl Tiles {
    pub fn new(assets: &mut Assets<Texture>) -> Result<Self> {
        let images = (0..LAYERS).map(image).collect::<Result<Vec<_>>>()?;
        let handles = images
            .iter()
            .map(|img| assets.insert(img.texture().clone()))
            .collect();
        Ok(Self { handles, images })
    }

    pub fn populate(&self, world: &mut World) -> Result<Entity> {
        let size = TextureSize::new(TEXELS, TEXELS)?;
        let regions = self
            .handles
            .iter()
            .map(|&id| TextureRegion::new(id, size, PixelPoint::default(), size))
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let count = (SIDE * SIDE) as usize;
        let mut tiles = Vec::with_capacity(count);
        let mut flips = Vec::with_capacity(count);
        for row in 0..SIDE {
            for col in 0..SIDE {
                tiles.push(Some((col + 3 * row) % LAYERS));
                flips.push(TileFlip2d::from_tiled_gid_flags(
                    ((col + 5 * row) % 8) << 29,
                ));
            }
        }
        let map = TileMap2d::new([SIDE; 2], [16.0, 12.0], regions, tiles)?
            .with_position([-8192.0, -6144.0])
            .with_flips(flips)?;
        let mut levels = TileLevels2d::default();
        levels.insert(TileLevel2d {
            id: "grid".into(),
            name: "Сетка".into(),
            map,
            collision: TileCollision2d::new([SIDE; 2], vec![false; count])?,
        })?;
        levels.activate("grid")?;
        // Первый спрайт полупрозрачен в текстуре, второй через tint.
        for (index, x, y, order, alpha) in [(12, 0, 4, 2, 0.5), (3, 4, 0, 1, 1.0)] {
            let region = TextureRegion::new(
                self.handles[index],
                size,
                PixelPoint { x, y },
                TextureSize::new(4, 4)?,
            )?;
            world.spawn(
                Sprite2d::new(region)
                    .with_size([128.0, 72.0])
                    .with_tint([1.0, 1.0, 1.0, alpha])
                    .with_layer(order),
            );
        }
        Ok(world.spawn((levels, TileQueryCache2d::default())).id())
    }
}

/// Контрольные 8×8 RGBA8 без фильтра. В приложении эти же аргументы
/// даёт готовый массив из `TextureUploader` (см. README).
pub fn bind(scene: &mut Game2dScene, frame: &RenderFrame<'_>, tiles: &Tiles) -> Result<()> {
    let data: Vec<u8> = tiles
        .images
        .iter()
        .flat_map(|img| img.pixels().iter().copied())
        .collect();
    let texture = frame.device().create_texture_with_data(
        frame.queue(),
        &wgpu::TextureDescriptor {
            label: Some("scene tile array"),
            size: wgpu::Extent3d {
                width: TEXELS,
                height: TEXELS,
                depth_or_array_layers: LAYERS,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        TextureDataOrder::LayerMajor,
        &data,
    );
    let sampler = frame
        .device()
        .create_sampler(&wgpu::SamplerDescriptor::default());
    scene.bind_texture_array(frame, &tiles.handles, &texture, &sampler)?;
    Ok(())
}

pub fn edit(levels: &mut TileLevels2d) -> Result<()> {
    let mut edit = levels.edit()?;
    edit.paint_world(
        [-191.0, -107.0],
        TileStamp2d {
            tile: None,
            solid: false,
        },
    )?;
    edit.paint(
        [501, 503],
        TileStamp2d {
            tile: Some(13),
            solid: false,
        },
    )?;
    edit.set_flip([501, 503], TileFlip2d::from_tiled_gid_flags(0xa000_0000))?;
    edit.commit()?;
    Ok(())
}

fn blend(dst: &mut [u8; 4], src: [u8; 4], tint_alpha: f64) {
    let alpha = f64::from(src[3]) / 255.0 * tint_alpha;
    for i in 0..3 {
        let srgb = f64::from(src[i]) / 255.0;
        // Все каналы палитры выше порога 0.04045.
        let linear = ((srgb + 0.055) / 1.055).powf(2.4);
        dst[i] = (linear * 255.0 * alpha + f64::from(dst[i]) * (1.0 - alpha)).round() as u8;
    }
}

// Обратное отображение из экранного пикселя в квадрант исходной картинки.
// Не использует SpriteDraw, матрицу камеры или преобразование TileFlip2d.
pub fn reference([x, y]: [i32; 2], edited: bool) -> [u8; 4] {
    let col = (x + 8192) as u32 / 16;
    let row = (y + 6144) as u32 / 12;
    let mut pixel = [0, 0, 0, 255];
    if !(edited && [col, row] == [500, 503]) {
        let (layer, flags) = if edited && [col, row] == [501, 503] {
            (13, 5)
        } else {
            ((col + 3 * row) % LAYERS, (col + 5 * row) % 8)
        };
        let mut right = (x.rem_euclid(16) >= 8) ^ (flags & 4 != 0);
        let mut bottom = (y.rem_euclid(12) >= 6) ^ (flags & 2 != 0);
        if flags & 1 != 0 {
            std::mem::swap(&mut right, &mut bottom);
        }
        blend(
            &mut pixel,
            color(layer, u32::from(right) + 2 * u32::from(bottom)),
            1.0,
        );
    }
    if (-64..64).contains(&x) && (-36..36).contains(&y) {
        blend(&mut pixel, color(3, 1), 1.0);
        blend(&mut pixel, color(12, 2), 0.5);
    }
    pixel
}
