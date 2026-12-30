//! Освещение тайлов и метки поверх мира без окна.
//!
//! `cargo run -p yuyib-render-2d --example lighting_2d -- target/lights.png`
//! Без пути к PNG пример выводит только статистику.

use std::{error::Error, fs::File, io::Write, path::PathBuf, time::Instant};

use yuyib_2d::{PixelPoint, TextureRegion};
use yuyib_assets::Assets;
use yuyib_image::{DecodePolicy, decode_bytes, encode_png_rgba8};
use yuyib_render::{ClearColor, OffscreenRenderer, RenderFrame, wgpu};
use yuyib_render_2d::{
    Camera2d, LightRenderer2d, Lighting2d, PointLight2d, ShadowRect2d, SpriteClipRect2d,
    SpriteDraw, SpriteRenderer, prepare_sprite_batch,
};

const WIDTH: u32 = 960;
const HEIGHT: u32 = 540;
const FRAMES: u32 = 120;

fn tiles(region: TextureRegion) -> (Vec<SpriteDraw>, Vec<ShadowRect2d>) {
    let mut draws = Vec::new();
    let mut walls = Vec::new();
    for row in 0_u16..10 {
        for col in 0_u16..19 {
            let x = 8.0 + f32::from(col) * 16.0;
            let y = 10.0 + f32::from(row) * 16.0;
            let solid = matches!(
                (col, row),
                (5, 2..=3)
                    | (5..=6, 6)
                    | (10..=11, 4)
                    | (10 | 17, 5)
                    | (14..=15, 2)
                    | (13, 7..=8)
                    | (2, 7)
            );
            let tile = SpriteDraw::new(region).with_position([x + 8.0, y + 8.0]);
            if solid {
                walls.push(ShadowRect2d::new([x, y], [16.0; 2]));
                draws.push(tile.with_size([16.0; 2]).with_tint([0.11, 0.12, 0.18, 1.0]));
                draws.push(
                    tile.with_position([x + 8.0, y + 6.5])
                        .with_size([14.0, 11.0])
                        .with_tint([0.74, 0.78, 0.93, 1.0]),
                );
            } else {
                let v = 0.63 + 0.02 * f32::from((row * 3 + col * 7) % 5);
                draws.push(tile.with_size([16.0; 2]).with_tint([0.43, 0.46, 0.49, 1.0]));
                draws.push(tile.with_size([15.0; 2]).with_tint([v, v, v, 1.0]));
            }
        }
    }
    (draws, walls)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Both encodings are UNORM8.
fn srgb_channel(channel: u8) -> u8 {
    let linear = f32::from(channel) / 255.0;
    let srgb = if linear <= 0.003_130_8 {
        12.92 * linear
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    };
    (srgb * 255.0).round() as u8
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let output = args.next().map(PathBuf::from);
    if args.next().is_some()
        || output.as_ref().is_some_and(|path| {
            !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
        })
    {
        return Err("lighting_2d [output.png]".into());
    }
    let mut target = OffscreenRenderer::new(WIDTH, HEIGHT)?;
    let adapter = target.with_raw_gpu(|device, _| device.adapter_info());
    println!(
        "{} {:?} {:?}",
        adapter.name, adapter.backend, adapter.device_type
    );
    let png = encode_png_rgba8(1, 1, &[255; 4])?;
    let image = decode_bytes(&png, DecodePolicy::default())?;
    let mut textures = Assets::new();
    let handle = textures.insert(image.texture().clone());
    let size = image.texture().size();
    let region = TextureRegion::new(handle, size, PixelPoint::default(), size)?;
    let (floor, walls) = tiles(region);
    let lights = [
        PointLight2d::new([62.0, 82.0], 106.0, [1.0, 0.35, 0.055]),
        PointLight2d::new([137.0, 48.0], 84.0, [0.58, 0.16, 0.96]),
        PointLight2d::new([235.0, 100.0], 114.0, [0.02, 0.79, 1.0]),
        PointLight2d::new([148.0, 141.0], 72.0, [1.0, 0.56, 0.12]),
    ];
    let camera = Camera2d::new([160.0, 90.0], 3.0);
    let mut lighting = Lighting2d::new([0.055, 0.075, 0.14], &lights, &walls);
    lighting.clip = Some(SpriteClipRect2d::new(24, 30, 912, 480));
    let mut world = prepare_sprite_batch(handle, size, floor)?;
    world.clip = lighting.clip;
    let markers = prepare_sprite_batch(
        handle,
        size,
        lights.iter().map(|light| {
            SpriteDraw::new(region)
                .with_position(light.position)
                .with_size([4.0; 2])
                .with_rotation(std::f32::consts::FRAC_PI_4)
        }),
    )?;

    let clear = ClearColor::linear(0.006, 0.009, 0.016, 1.0);
    let mut state = None;
    let mut last = None;
    let mut render = |frame: &mut RenderFrame<'_>, lit: bool| {
        let (sprites, gpu, pass) = state.get_or_insert_with(|| {
            let sprites = SpriteRenderer::new_for_frame(frame);
            let gpu = sprites
                .upload_rgba8_for_frame(frame, handle, &image)
                .expect("white pixel");
            (sprites, gpu, LightRenderer2d::new_for_frame(frame))
        });
        sprites.draw(frame, camera, gpu, &world).expect("world");
        if lit {
            last = Some(pass.draw(frame, camera, lighting).expect("lighting"));
        }
        sprites.draw(frame, camera, gpu, &markers).expect("markers");
    };

    let wait = |target: &OffscreenRenderer| {
        target.with_raw_gpu(|device, _| device.poll(wgpu::PollType::wait_indefinitely()))
    };
    println!(
        "{WIDTH}x{HEIGHT}, {} sprites, {} walls",
        world.len() + markers.len(),
        walls.len()
    );
    for lit in [false, true] {
        for _ in 0..8 {
            target.render_frame(clear, |frame| render(frame, lit));
        }
        wait(&target)?;
        let start = Instant::now();
        for _ in 0..FRAMES {
            target.render_frame(clear, |frame| render(frame, lit));
        }
        wait(&target)?;
        let ms = start.elapsed().as_secs_f64() * 1000.0 / f64::from(FRAMES);
        println!("lighting={lit}, {FRAMES} frames, {ms:.3} ms/frame");
    }
    println!("{:?}", last.unwrap());

    if let Some(path) = output {
        let mut pixels = target.capture_rgba8()?.into_pixels();
        // The offscreen target stores linear RGB. Encode sRGB for PNG viewers.
        let lut: [u8; 256] = std::array::from_fn(|i| srgb_channel(u8::try_from(i).unwrap()));
        for pixel in pixels.as_chunks_mut::<4>().0 {
            for c in &mut pixel[..3] {
                *c = lut[usize::from(*c)];
            }
        }
        let png = encode_png_rgba8(WIDTH, HEIGHT, &pixels)?;
        File::create_new(path)?.write_all(&png)?;
    }
    Ok(())
}
