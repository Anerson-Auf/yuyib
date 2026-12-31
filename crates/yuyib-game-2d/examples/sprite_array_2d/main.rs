//! Один и тот же снимок сцены на отдельных D2 и одном D2Array.
//! `cargo run --release -p yuyib-game-2d --example sprite_array_2d`

#![forbid(unsafe_code)]

mod fixture;
mod measure;

use std::{error::Error, fs::File, io::Write, path::Path};

use yuyib_assets::Assets;
use yuyib_ecs::prelude::World;
use yuyib_game_2d::{
    DrawBudget2d, Game2dScene, Game2dSceneConfig, Game2dSceneStats, TileLevels2d, TileQueryCache2d,
};
use yuyib_render::{
    ClearColor, OffscreenRenderer, TextureReadbackFormat, read_texture_rgba8, wgpu,
};
use yuyib_render_2d::{Camera2d, SpriteTarget2d};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const FULL: [u32; 2] = [1920, 1080];
const SMALL: [u32; 2] = [640, 360];
const CLEAR: ClearColor = ClearColor::linear(0.0, 0.0, 0.0, 1.0);

#[derive(Clone, Copy)]
struct Shot {
    name: &'static str,
    size: [u32; 2],
    center: [i32; 2],
    edited: bool,
    visible: usize,
}

const HOME: Shot = Shot {
    name: "home",
    size: FULL,
    center: [0; 2],
    edited: false,
    visible: 10_800,
};
const SHOTS: [Shot; 6] = [
    HOME,
    Shot {
        name: "edit",
        edited: true,
        visible: 10_799,
        ..HOME
    },
    Shot {
        name: "pan",
        center: [339, -149],
        edited: true,
        visible: 11_010,
        ..HOME
    },
    Shot {
        name: "undo",
        size: SMALL,
        visible: 1_200,
        ..HOME
    },
    Shot {
        name: "redo",
        size: SMALL,
        edited: true,
        visible: 1_199,
        ..HOME
    },
    Shot {
        name: "restored",
        ..HOME
    },
];

fn read(host: &OffscreenRenderer, target: &SpriteTarget2d) -> Result<Vec<u8>> {
    let [width, height] = target.size();
    Ok(host.with_raw_gpu(|device, queue| {
        read_texture_rgba8(
            device,
            queue,
            target.texture(),
            width,
            height,
            TextureReadbackFormat::Rgba8,
        )
    })?)
}

fn check_stats(stats: Game2dSceneStats, shot: Shot, calls: usize, resident: usize) -> Result<()> {
    if stats.visible_tiles != shot.visible
        || stats.visible_sprites != 2
        || stats.drawn_sprites != shot.visible + 2
        || stats.draw_calls != calls
        || stats.resident_textures != resident
        || stats.missing_texture_draws != 0
        || stats.budget_limited_draws != 0
        || stats.pending_textures != 0
    {
        return Err(format!(
            "{} expected {} tiles, {calls} draws, got {stats:?}",
            shot.name, shot.visible
        )
        .into());
    }
    Ok(())
}

fn compare(shot: Shot, reference: &[u8], pixels: &[u8]) -> Result<u8> {
    let [w, h] = shot.size;
    if pixels.len() != (w * h * 4) as usize || reference.len() != pixels.len() {
        return Err(format!("{} expected {w}x{h} RGBA8", shot.name).into());
    }
    if reference != pixels {
        let bad = reference
            .as_chunks::<4>()
            .0
            .iter()
            .zip(pixels.as_chunks::<4>().0)
            .filter(|(a, b)| a != b)
            .count();
        return Err(format!("{} D2 and D2Array differ in {bad} pixels", shot.name).into());
    }
    let mut max_delta = 0;
    for (i, rgba) in pixels.as_chunks::<4>().0.iter().enumerate() {
        let x = shot.center[0] + (i % w as usize) as i32 - w as i32 / 2;
        let y = shot.center[1] + (i / w as usize) as i32 - h as i32 / 2;
        let expected = fixture::reference([x, y], shot.edited);
        for (&actual, channel) in rgba.iter().zip(expected) {
            max_delta = max_delta.max(actual.abs_diff(channel));
        }
        if max_delta > 2 {
            return Err(format!(
                "{} at ({x},{y}) expected {expected:?}, got {rgba:?}",
                shot.name
            )
            .into());
        }
    }
    Ok(max_delta)
}

fn run(bench: bool, output: Option<&Path>) -> Result<()> {
    let mut host = Box::new(OffscreenRenderer::new(1, 1)?);
    let adapter = host.with_raw_gpu(|device, _| device.adapter_info());
    println!(
        "{} {:?} {:?} driver={} {}",
        adapter.name, adapter.backend, adapter.device_type, adapter.driver, adapter.driver_info
    );
    if !matches!(
        adapter.device_type,
        wgpu::DeviceType::DiscreteGpu | wgpu::DeviceType::IntegratedGpu
    ) {
        return Err("нужен физический GPU".into());
    }
    let mut assets = Assets::new();
    let tiles = fixture::Tiles::new(&mut assets)?;
    let mut world = World::new();
    let entity = tiles.populate(&mut world)?;
    let scene = |calls| -> Result<_> {
        Ok(Game2dScene::new(Game2dSceneConfig {
            draw_budget: DrawBudget2d::new(2, 12_000, calls)?,
            ..Default::default()
        }))
    };
    let mut separate = scene(12_002)?;
    let mut array = scene(1)?;
    for (&handle, image) in tiles.handles.iter().zip(&tiles.images) {
        separate.queue_texture(handle, image.clone())?;
    }
    let mut init = None;
    host.render_frame(CLEAR, |frame| {
        init = Some((
            SpriteTarget2d::new_for_frame(frame, FULL, 1920 * 1080),
            fixture::bind(&mut array, frame, &tiles),
        ));
    });
    let (target, bound) = init.ok_or("initialization skipped")?;
    bound?;
    let mut target = target?;
    let mut initial = Vec::new();
    for shot in SHOTS {
        {
            let mut levels = world
                .get_mut::<TileLevels2d>(entity)
                .ok_or("missing levels")?;
            match shot.name {
                "edit" => fixture::edit(&mut levels)?,
                "undo" | "restored" => {
                    levels.undo()?.ok_or("missing undo")?;
                }
                "redo" => {
                    levels.redo()?.ok_or("missing redo")?;
                }
                _ => {}
            }
        }
        target.resize(shot.size)?;
        let camera = Camera2d::new(shot.center.map(|n| n as f32), 1.0);
        *array.camera_mut() = camera;
        *separate.camera_mut() = camera;
        let snapshot = array.extract_snapshot(&mut world, shot.size)?;
        let runs = 1 + snapshot
            .draws()
            .windows(2)
            .filter(|pair| pair[0].region.texture() != pair[1].region.texture())
            .count();
        let (d2, _) = measure::draw(&mut host, &target, &mut separate, &snapshot)?;
        check_stats(d2, shot, runs, tiles.handles.len())?;
        let reference = read(&host, &target)?;
        let (packed, _) = measure::draw(&mut host, &target, &mut array, &snapshot)?;
        check_stats(packed, shot, 1, 1)?;
        let pixels = read(&host, &target)?;
        let delta = compare(shot, &reference, &pixels)?;
        println!(
            "{} {}x{} tiles={} sprites=2 D2={} D2Array={} exact={} max_cpu_delta={delta}",
            shot.name,
            shot.size[0],
            shot.size[1],
            packed.visible_tiles,
            d2.draw_calls,
            packed.draw_calls,
            pixels.len() / 4
        );
        if let Some(dir) = output {
            File::create_new(dir.join(format!("{}.rgba", shot.name)))?.write_all(&pixels)?;
        }
        if shot.name == "home" {
            initial = pixels;
            if bench {
                measure::bench(
                    "D2",
                    &mut host,
                    &target,
                    &mut separate,
                    &mut world,
                    runs,
                    tiles.handles.len(),
                )?;
                measure::bench("D2Array", &mut host, &target, &mut array, &mut world, 1, 1)?;
            }
        } else if shot.name == "restored" && initial != pixels {
            return Err("restored frame changed".into());
        }
    }
    let cache = world
        .get::<TileQueryCache2d>(entity)
        .ok_or("missing tile cache")?
        .stats();
    if cache.rebuilds != 1 || cache.patched_cells != 8 {
        return Err(format!("unexpected cache updates {cache:?}").into());
    }
    println!(
        "indexed={} patched={} rebuilds={}",
        cache.indexed_cells, cache.patched_cells, cache.rebuilds
    );
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [] => run(true, None),
        [flag] if flag == "--check" => run(false, None),
        [flag, dir] if flag == "--capture" => {
            std::fs::create_dir(dir)?;
            run(true, Some(Path::new(dir)))
        }
        _ => Err("usage: sprite_array_2d [--check | --capture NEW_DIRECTORY]".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a physical DX12 or Vulkan adapter"]
    fn scene_matches_d2_and_cpu_through_edits_and_resizes() -> Result<()> {
        run(false, None)
    }
}
