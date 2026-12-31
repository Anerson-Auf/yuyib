//! cargo run --release -p yuyib-game-2d --example tile_shadows_2d

use std::{error::Error, path::PathBuf, time::Instant};

use yuyib_2d::{PixelPoint, TextureRegion};
use yuyib_assets::Assets;
use yuyib_ecs::prelude::{Entity, World};
use yuyib_game_2d::{
    Game2dScene, Sprite2d, TileCacheLimits2d, TileLevel2d, TileLevels2d, TileMapComposer2d,
    TileQueryCache2d, TileShadowLimits2d, TileStamp2d,
};
use yuyib_image::{DecodePolicy, decode_bytes, encode_png_rgba8};
use yuyib_render::{ClearColor, OffscreenRenderer, RenderViewport};
use yuyib_render_2d::{Camera2d, Lighting2d, PointLight2d, SpriteClipRect2d};

mod checks;
#[cfg(feature = "rapier2d")]
mod floors;

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const CAMERA: Camera2d = Camera2d::new([32.0, 0.0], 2.0);
const LIGHTS: [PointLight2d; 2] = [
    PointLight2d::new([-16.0, 0.0], 96.0, [1.0, 0.35, 0.1]),
    PointLight2d::new([-14.0, 3.0], 75.0, [0.0, 0.45, 0.3]),
];
const FLOOR: TileStamp2d = TileStamp2d::filled(0, false);

fn lighting() -> Lighting2d<'static> {
    let mut lighting = Lighting2d::new([0.125; 3], &LIGHTS, &[]);
    lighting.clip = Some(SpriteClipRect2d::new(4, 4, 120, 64));
    lighting.budget.max_occluders = 2;
    lighting.budget.max_shadow_pairs = 4;
    lighting.budget.max_pixel_tests = 60_000;
    lighting
}

fn level(id: &str, side: u32, region: TextureRegion, walls: bool) -> Result<TileLevel2d> {
    let mid = side / 2;
    let mut grid = TileMapComposer2d::new([side; 2], [4.0, 3.0], vec![region])?.fill(Some(0));
    if walls {
        // Стена целиком левее камеры, проём проходит через стык двух чанков.
        grid = grid.stamp([0, 0, side, side], |x, y| {
            let wall = x % 32 == 25 || (x == mid - 2 && (mid - 12..mid + 12).contains(&y));
            wall.then_some(TileStamp2d::filled(0, true))
        })?;
    }
    let (map, collision) = grid.build()?;
    Ok(TileLevel2d {
        id: id.into(),
        name: id.into(),
        map: map.with_position([-(mid as f32) * 4.0, -(mid as f32) * 3.0]),
        collision,
    })
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let output = match (args.next(), args.next(), args.next()) {
        (None, None, None) => None,
        (Some(flag), Some(dir), None) if flag == "--capture" => {
            std::fs::create_dir(&dir)?;
            Some(PathBuf::from(dir))
        }
        _ => return Err("usage: tile_shadows_2d [--capture NEW_DIRECTORY]".into()),
    };
    run(output.as_deref())
}

fn run(output: Option<&std::path::Path>) -> Result<()> {
    let mut target = OffscreenRenderer::new(128, 72)?;
    target.with_raw_gpu(|device, _| {
        let adapter = device.adapter_info();
        println!("{} {:?}", adapter.name, adapter.backend);
    });
    let mut assets = Assets::new();
    let image = decode_bytes(&encode_png_rgba8(1, 1, &[255; 4])?, DecodePolicy::default())?;
    let handle = assets.insert(image.texture().clone());
    let size = image.texture().size();
    let region = TextureRegion::new(handle, size, PixelPoint::default(), size)?;
    let mut scene = Game2dScene::default();
    scene.queue_texture(handle, image.clone())?;
    scene.set_tile_shadow_limits(TileShadowLimits2d {
        max_chunk_queries: 8,
        max_rectangle_tests: 12,
    });
    *scene.camera_mut() = CAMERA;

    let mut reference = Vec::new();
    for side in [65, 1024] {
        let mut world = World::new();
        let mut levels = TileLevels2d::default();
        levels.insert(level("A", side, region, true)?)?;
        levels.insert(level("B", 65, region, false)?)?;
        levels.activate("A")?;
        let cache = TileQueryCache2d::retaining(TileCacheLimits2d::default(), 1024);
        let id = world.spawn((levels, cache)).id();
        world.spawn(
            Sprite2d::new(region)
                .with_position([42.0, 0.0])
                .with_size([8.0, 12.0])
                .with_tint([0.3, 0.7, 0.5, 0.5])
                .with_layer(1),
        );

        for (i, step) in ["closed", "open", "undo", "redo", "floor_b", "return"]
            .into_iter()
            .enumerate()
        {
            {
                let mut levels = world.get_mut::<TileLevels2d>(id).unwrap();
                match step {
                    "open" => {
                        let mut edit = levels.edit()?;
                        edit.fill_rect([side / 2 - 2, side / 2 - 1, 1, 2], FLOOR)?;
                        assert_eq!(edit.commit()?.cells().len(), 2);
                    }
                    "undo" => assert!(levels.undo()?.is_some()),
                    "redo" => assert!(levels.redo()?.is_some()),
                    "floor_b" => levels.activate("B")?,
                    "return" => levels.activate("A")?,
                    _ => {}
                }
            }
            let mut stats = None;
            let image = target.render_and_capture_rgba8(
                ClearColor::linear(0.0, 0.0, 0.0, 1.0),
                |frame| {
                    stats = Some(scene.render_lit(frame, &mut world, lighting()));
                },
            )?;
            let stats = stats.unwrap()?;
            assert_eq!(stats.shadows.visited_chunks, 4);
            assert_eq!(stats.shadows.rebuilt_chunks, [4, 2, 2, 2, 0, 4][i]);
            assert_eq!(
                stats.lighting.shadow_pairs,
                if step == "floor_b" { 0 } else { 4 }
            );
            assert_eq!(
                (stats.scene.visible_tiles, stats.scene.visible_sprites),
                (192, 1)
            );
            assert_eq!((stats.scene.draw_calls, stats.lighting.draw_calls), (1, 1));
            let red = checks::probe(image.pixels(), step);
            if side == 65 {
                let full = checks::full_walls(&mut target, &mut scene, &mut world, id)?;
                checks::same(step, image.pixels(), &full);
                reference.push(full);
            } else {
                checks::same(step, image.pixels(), &reference[i]);
                checks::save(output, step, image.pixels())?;
                println!(
                    "{step} red {red}, {} chunks, {} rebuilt, {} pairs, {} pixel tests",
                    stats.shadows.visited_chunks,
                    stats.shadows.rebuilt_chunks,
                    stats.lighting.shadow_pairs,
                    stats.lighting.pixel_tests
                );
            }
        }
        let cache = world.get::<TileQueryCache2d>(id).unwrap().stats();
        assert_eq!((cache.rebuilds, cache.patched_cells), (2, 6));
        if side == 1024 {
            timed_edits(&scene, &mut world, id)?;
            checks::full_hd(&mut world, id, region, &image, &reference[..2], output)?;
            checks::views(&mut target, &mut scene, &mut world, id, output)?;
        }
    }
    Ok(())
}

fn timed_edits(scene: &Game2dScene, world: &mut World, id: Entity) -> Result<()> {
    let view = RenderViewport::new(0, 0, 128, 72)?;
    let mut times = Vec::new();
    for i in 0..(128 + 1024) {
        {
            let mut levels = world.get_mut::<TileLevels2d>(id).unwrap();
            let delta = if i % 2 == 0 {
                levels.undo()?
            } else {
                levels.redo()?
            };
            assert_eq!(delta.unwrap().cells().len(), 2);
        }
        let start = Instant::now();
        let snapshot = scene.extract_lit_snapshot(world, view, lighting())?;
        let elapsed = start.elapsed();
        assert_eq!(snapshot.shadows().rebuilt_chunks, 2);
        assert_eq!(snapshot.shadows().visited_chunks, 4);
        if i >= 128 {
            times.push(elapsed);
        }
    }
    let cache = world.get::<TileQueryCache2d>(id).unwrap().stats();
    assert_eq!(
        (cache.rebuilds, cache.patched_cells),
        (2, 6 + 2 * (128 + 1024))
    );
    times.sort_unstable();
    println!(
        "1024x1024, 1024 CPU snapshots after 128 warmups, median {:?}, p95 {:?}",
        times[511], times[972]
    );
    Ok(())
}

#[test]
#[ignore = "requires a DX12 or Vulkan adapter"]
fn tile_shadows_match_all_cells_and_survive_live_edits() {
    run(None).unwrap();
}
