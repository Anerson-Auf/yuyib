//! Детерминированная сцена из одного атласа 2 × 2.

use std::f32::consts::FRAC_PI_2;

use yuyib_2d::{PixelPoint, TextureRegion, TextureSize};
use yuyib_assets::Assets;
use yuyib_image::{DecodePolicy, decode_bytes, encode_png_rgba8};
use yuyib_render::{ClearColor, RenderFrame};
use yuyib_render_2d::{
    Camera2d, GpuSpriteTexture, LightRenderer2d, Lighting2d, LightingBudget2d, LightingStats2d,
    PointLight2d, PreparedSpriteBatch, ShadowRect2d, SpriteClipRect2d, SpriteDraw, SpriteDrawStats,
    SpriteRenderer, prepare_sprite_batch,
};

use super::Result;

pub const FULL: [u32; 2] = [1920, 1080];
pub const LIMIT: u64 = 1920 * 1080;

#[derive(Clone, Copy, Debug)]
pub struct Shot {
    pub name: &'static str,
    pub size: [u32; 2],
    pub center: [i32; 2],
    pub zoom: i32,
    pub visible: u32,
    pub lights: u32,
}

pub const HOME: Shot = Shot {
    name: "home",
    size: FULL,
    center: [0, 0],
    zoom: 1,
    visible: 904,
    lights: 2,
};
pub const PAN: Shot = Shot {
    name: "pan",
    center: [640, -96],
    visible: 867,
    lights: 3,
    ..HOME
};
pub const SMALL: Shot = Shot {
    name: "small",
    size: [962, 542],
    center: [112, 0],
    zoom: 2,
    visible: 70,
    lights: 2,
};

pub fn clear() -> ClearColor {
    ClearColor::linear(4.0 / 255.0, 6.0 / 255.0, 11.0 / 255.0, 1.0)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Control {
    Normal,
    NoShadows,
    NoClip,
    WrongOrder,
}

const LIGHTS: [PointLight2d; 3] = [
    PointLight2d::new([0.0, 0.0], 480.0, [0.85, 0.42, 0.12]),
    PointLight2d::new([-288.0, 144.0], 352.0, [0.08, 0.48, 0.95]),
    PointLight2d::new([1192.0, -144.0], 256.0, [0.55, 0.9, 0.24]),
];

fn tint(bytes: [u8; 4]) -> [f32; 4] {
    bytes.map(|value| f32::from(value) / 255.0)
}

pub struct Scene {
    sprites: SpriteRenderer,
    texture: GpuSpriteTexture,
    world: PreparedSpriteBatch,
    reversed: PreparedSpriteBatch,
    walls: [ShadowRect2d; 4],
    light: LightRenderer2d,
    overlay: PreparedSpriteBatch,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Counts {
    pub world: SpriteDrawStats,
    pub lights: LightingStats2d,
    pub overlay: SpriteDrawStats,
}

impl Scene {
    pub fn new(frame: &RenderFrame<'_>) -> Result<Self> {
        let atlas = encode_png_rgba8(
            2,
            2,
            &[
                255, 255, 255, 255, 255, 255, 255, 128, 255, 0, 0, 255, 0, 255, 255, 255,
            ],
        )?;
        let image = decode_bytes(&atlas, DecodePolicy::default())?;
        let size = image.texture().size();
        let mut textures = Assets::new();
        let handle = textures.insert(image.texture().clone());
        let region = |x, y, width| -> Result<_> {
            Ok(TextureRegion::new(
                handle,
                size,
                PixelPoint { x, y },
                TextureSize::new(width, 1)?,
            )?)
        };
        let white = SpriteDraw::new(region(0, 0, 1)?);
        let half = SpriteDraw::new(region(1, 0, 1)?);
        let marker = SpriteDraw::new(region(0, 1, 2)?);
        let mut world = Vec::new();
        for row in -24_i32..24 {
            for col in -32_i32..32 {
                let (x, y) = ((col * 64) as f32, (row * 48) as f32);
                let color = if (row + col).rem_euclid(2) == 0 {
                    [148, 166, 188, 255]
                } else {
                    [96, 114, 132, 255]
                };
                world.push(
                    white
                        .with_position([x + 32.0, y + 24.0])
                        .with_size([64.0, 48.0])
                        .with_tint(tint(color)),
                );
                if col.rem_euclid(3) == 1 && row.rem_euclid(3) == 1 {
                    // Передний прямоугольник намеренно добавлен первым.
                    world.push(
                        white
                            .with_position([x + 31.0, y + 28.0])
                            .with_size([26.0, 24.0])
                            .with_tint(tint([255, 72, 12, 160]))
                            .with_layer(2),
                    );
                    world.push(
                        half.with_position([x + 22.0, y + 20.0])
                            .with_size([32.0, 28.0])
                            .with_tint(tint([16, 185, 255, 255]))
                            .with_layer(1),
                    );
                    world.push(
                        marker
                            .with_position([x + 50.0, y + 24.0])
                            .with_rotation(FRAC_PI_2)
                            .with_size([24.0, 8.0])
                            .with_layer(3),
                    );
                }
            }
        }
        let walls = std::array::from_fn(|i| {
            let y = -64.0 + 32.0 * i as f32;
            world.push(
                white
                    .with_position([144.0, y + 16.0])
                    .with_size([32.0; 2])
                    .with_tint(tint([46, 49, 74, 255]))
                    .with_layer(4),
            );
            ShadowRect2d::new([128.0, y], [32.0; 2])
        });
        let overlay = white
            .with_position([60.0, 24.0])
            .with_size([84.0, 24.0])
            .with_tint(tint([254, 218, 48, 255]));
        let sprites = SpriteRenderer::new_for_frame(frame);
        let texture = sprites.upload_rgba8_for_frame(frame, handle, &image)?;
        let reversed = prepare_sprite_batch(
            handle,
            size,
            world.iter().map(|&draw| {
                if draw.layer == 2 {
                    draw.with_layer(1)
                } else {
                    draw
                }
            }),
        )?;
        let world = prepare_sprite_batch(handle, size, world)?;
        println!(
            "world={} walls={} lights={}",
            world.len(),
            walls.len(),
            LIGHTS.len()
        );
        Ok(Self {
            sprites,
            texture,
            world,
            reversed,
            walls,
            light: LightRenderer2d::new_for_frame(frame),
            overlay: prepare_sprite_batch(handle, size, [overlay])?,
        })
    }

    pub fn draw(
        &mut self,
        frame: &mut RenderFrame<'_>,
        shot: Shot,
        control: Control,
    ) -> Result<Counts> {
        let [w, h] = shot.size;
        if frame.draw_size() != shot.size || frame.surface_size() != shot.size {
            return Err(format!(
                "{} expected {:?}, received {:?}",
                shot.name,
                shot.size,
                frame.draw_size()
            )
            .into());
        }
        let camera = Camera2d::new(shot.center.map(|v| v as f32), shot.zoom as f32);
        let clip =
            (control != Control::NoClip).then(|| SpriteClipRect2d::new(41, 29, w - 100, h - 64));
        let batch = if control == Control::WrongOrder {
            &mut self.reversed
        } else {
            &mut self.world
        };
        batch.clip = clip;
        let world = self.sprites.draw(frame, camera, &self.texture, batch)?;
        let walls = if control == Control::NoShadows {
            &[][..]
        } else {
            &self.walls[..]
        };
        let mut lighting = Lighting2d::new([0.16, 0.20, 0.25], &LIGHTS, walls);
        lighting.clip = clip;
        lighting.budget = LightingBudget2d {
            max_lights: 3,
            max_occluders: 4,
            max_shadow_pairs: 4,
            max_pixel_tests: 8 * 1024 * 1024,
        };
        let lights = self.light.draw(frame, camera, lighting)?;
        let screen = Camera2d::new([w as f32 * 0.5, h as f32 * 0.5], 1.0);
        let overlay = self
            .sprites
            .draw(frame, screen, &self.texture, &self.overlay)?;
        Ok(Counts {
            world,
            lights,
            overlay,
        })
    }
}
