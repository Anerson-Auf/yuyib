//! Пиксельное сравнение двух камер на одном WGPU-устройстве без окна.
//! `cargo run -p yuyib-render-3d --example mesh_instancing`

use std::error::Error;

use yuyib_assets::Assets;
use yuyib_ecs::{ViewMask, prelude::World};
use yuyib_game_3d::{Model3d, Transform3d};
use yuyib_model::{Material, Model};
use yuyib_render::{CapturedFrameRgba8, ClearColor, OffscreenRenderer, RenderViewport};
use yuyib_render_3d::{Game3dScene, Game3dSceneConfig, SceneDrawStats, SceneSnapshot3d};

const WIDTH: u32 = 432;
const HEIGHT: u32 = 304;
const COUNTS: [u64; 2] = [513, 520];

fn blocks(models: &mut Assets<Model>) -> Result<World, Box<dyn Error>> {
    let mut world = World::new();
    let mut cubes = Vec::new();
    for color in [[0.92, 0.06, 0.01, 1.0], [0.03, 0.35, 0.96, 1.0]] {
        let mut cube = Model::cube(0.5)?;
        let material = cube.add_material(
            Material::new()
                .with_base_color_factor(color)
                .with_metallic_roughness(0.0, 0.9),
        )?;
        cube.set_primitive_material(0, 0, material)?;
        cubes.push(Model3d::new(models.insert(cube)));
    }
    for (mask, columns, rows, sign) in [
        (ViewMask::BASE, 27_u16, 19_u16, 1.0),
        (ViewMask::from_bits(2), 26, 20, -1.0),
    ] {
        for y in 0..rows {
            for x in 0..columns {
                let center = [
                    f32::from(x) - f32::from(columns - 1) * 0.5,
                    f32::from(y) - f32::from(rows - 1) * 0.5,
                    f32::from((x + y) % 4) * 0.1,
                ];
                let (s, c) = (0.07 * f32::from(x % 7)).sin_cos();
                let transform = Transform3d::from_translation(center)
                    .with_rotation([0.0, s, 0.0, c])
                    .with_scale([sign * 0.64, 0.45 + f32::from(y % 4) * 0.1, 0.42]);
                world.spawn((cubes[usize::from((x + y) % 2)], transform, mask));
            }
        }
    }
    Ok(world)
}

fn snapshots(
    scene: &mut Game3dScene,
    models: &Assets<Model>,
    world: &mut World,
) -> Result<[SceneSnapshot3d; 2], Box<dyn Error>> {
    scene.set_view_mask(ViewMask::BASE);
    scene.camera_mut().position = [0.0, 0.0, 18.0];
    let left = scene.extract_snapshot(world, models, [WIDTH, HEIGHT])?;
    scene.set_view_mask(ViewMask::from_bits(2));
    scene.camera_mut().position = [0.45, 0.25, 19.5];
    let right = scene.extract_snapshot(world, models, [WIDTH, HEIGHT])?;
    Ok([left, right])
}

fn capture(
    target: &mut OffscreenRenderer,
    models: &Assets<Model>,
    scene: &mut Game3dScene,
    views: &[SceneSnapshot3d; 2],
    order: [usize; 2],
) -> Result<(CapturedFrameRgba8, [SceneDrawStats; 2]), Box<dyn Error>> {
    let mut stats = [SceneDrawStats::default(); 2];
    let pixels =
        target.render_and_capture_rgba8(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
            for i in order {
                let x = if i == 0 { 0 } else { WIDTH };
                let view = RenderViewport::new(x, 0, WIDTH, HEIGHT).expect("valid viewport");
                stats[i] = frame
                    .with_viewport(view, |part| {
                        scene
                            .draw_snapshot(part, models, &views[i])
                            .expect("draw snapshot")
                            .draw
                    })
                    .expect("viewport fits");
            }
        })?;
    Ok((pixels, stats))
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut models = Assets::new();
    let mut world = blocks(&mut models)?;
    let config = Game3dSceneConfig::new(520)?;
    let root = env!("CARGO_MANIFEST_DIR");
    let mut single = Game3dScene::new(root, config.with_instancing(false))?;
    let mut batched = Game3dScene::new(root, config)?;
    let views = snapshots(&mut batched, &models, &mut world)?;
    world.clear_entities();
    let mut target = OffscreenRenderer::new(WIDTH * 2, HEIGHT)?;
    let (reference, singles) = capture(&mut target, &models, &mut single, &views, [0, 1])?;
    let (image, first) = capture(&mut target, &models, &mut batched, &views, [0, 1])?;
    let (reverse, warm) = capture(&mut target, &models, &mut batched, &views, [1, 0])?;
    let mut coverage = [[0_usize; 2]; 2];
    for (i, pixel) in reference.pixels().as_chunks::<4>().0.iter().enumerate() {
        let half = (i / WIDTH as usize) % 2;
        if pixel[0] > pixel[2] && pixel[0] > 16 {
            coverage[half][0] += 1;
        }
        if pixel[2] > pixel[0] && pixel[2] > 16 {
            coverage[half][1] += 1;
        }
    }
    for (i, count) in COUNTS.into_iter().enumerate() {
        assert!(coverage[i].iter().all(|&pixels| pixels > 5_000));
        assert_eq!(singles[i].draw_calls, count);
        assert_eq!(singles[i].instanced_draw_calls, 0);
        for stats in [first[i], warm[i]] {
            assert_eq!(stats.draw_calls, 2);
            assert_eq!(stats.model_instances, count);
            assert_eq!(stats.instanced_draw_calls, if i == 0 { 1 } else { 2 });
            assert_eq!(stats.instance_page_writes, stats.instanced_draw_calls);
            assert_eq!(stats.primitive_draws, count);
            assert_eq!(stats.triangles, count * 12);
            assert_eq!(stats.instanced_instances, if i == 0 { 512 } else { 520 });
            assert_eq!(stats.instance_fallback_draws, 0);
        }
        assert_eq!(warm[i].instance_buffer_allocations, 0);
        assert_eq!(warm[i].cache_misses, 0);
        println!("view {i} single={count} {}", first[i].summary_line());
    }
    for frame in [&image, &reverse] {
        assert_eq!(frame.pixels().len(), reference.pixels().len());
        let differences = reference
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .zip(frame.pixels().as_chunks::<4>().0)
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(differences, 0, "RGBA8 mismatch");
    }
    println!(
        "coverage={coverage:?}, {} pixels per frame, identical RGBA8 in both orders",
        WIDTH * 2 * HEIGHT
    );
    Ok(())
}
