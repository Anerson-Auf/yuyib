//! Open the ZIP from `mapcheck bundle` without any source-map importers.
//!
//! ```text
//! cargo run -p yuyib --no-default-features --features cooked-world --example cooked_world -- floors.zip --gpu
//! ```

use std::{env, error::Error, fs::File, io::Read, path::Path};
use yuyib::{
    game_2d::{DrawBudget2d, Game2dSceneConfig, TextureCacheConfig2d},
    profile_2d::{WorldScene2d, world_bundle::MAX_BUNDLE_BYTES, world_file::MAX_CELLS},
    render::{ClearColor, OffscreenRenderer},
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn read(path: &Path) -> Result<Vec<u8>> {
    let source = File::open(path)?;
    if !source.metadata()?.is_file() {
        return Err("expected a regular file".into());
    }
    let mut bytes = Vec::new();
    source
        .take((MAX_BUNDLE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_BUNDLE_BYTES {
        return Err("world ZIP exceeds byte limit".into());
    }
    Ok(bytes)
}

fn verify_transfers(scene: &mut WorldScene2d) -> Result<usize> {
    let Some(trip) = scene.manifest().route.as_ref() else {
        return Ok(0);
    };
    let nav = scene.navigation()?;
    let field = nav.flow_to(trip.goal.point(), MAX_CELLS)?;
    if field.distance(trip.start.point())? != scene.plan().steps() {
        return Err("route and distance field disagree".into());
    }
    let transfers = scene
        .plan()
        .route
        .as_deref()
        .ok_or("route missing")?
        .windows(2)
        .filter(|p| p[0].0 != p[1].0)
        .map(|p| (p[0], p[1]))
        .collect::<Vec<_>>();
    let mut count = 0;
    for ((from, cell), (to, expected)) in transfers {
        if scene.active_id() != scene.manifest().levels[from].id
            || scene.follow_exit(cell) != Some(expected)
            || scene.active_id() != scene.manifest().levels[to].id
        {
            return Err("wrong transfer".into());
        }
        count += 1;
    }
    Ok(count)
}

fn dimensions([x, y]: [u32; 2]) -> Result<[f32; 2]> {
    Ok([f32::from(u16::try_from(x)?), f32::from(u16::try_from(y)?)])
}

fn capture(renderer: &mut OffscreenRenderer, scene: &mut WorldScene2d) -> Result<(Vec<u8>, usize)> {
    let [w, h] = dimensions(scene.active().nav.grid())?;
    let [width, height] = dimensions(renderer.size())?;
    let camera = scene.profile_mut().scene_mut().camera_mut();
    camera.position = [w / 2., h / 2.];
    camera.pixels_per_unit = (width / w).min(height / h);
    let mut stats = None;
    let image = renderer.render_and_capture_rgba8(ClearColor::linear(0., 0., 0., 1.), |frame| {
        stats = Some(scene.profile_mut().render(frame));
    })?;
    let stats = stats.ok_or("no frame")??;
    if stats.missing_texture_draws != 0
        || stats.budget_limited_draws != 0
        || stats.pending_textures != 0
    {
        return Err("incomplete frame".into());
    }
    println!(
        "level={} tiles={} draws={} uploads={}",
        scene.active_id(),
        stats.visible_tiles,
        stats.draw_calls,
        stats.uploaded_textures
    );
    Ok((image.into_pixels(), stats.uploaded_textures))
}

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let path = args
        .next()
        .ok_or("usage: cooked_world floors.zip [--gpu]")?;
    let gpu = match args.next() {
        None => false,
        Some(arg) if arg == "--gpu" && args.next().is_none() => true,
        _ => return Err("usage: cooked_world floors.zip [--gpu]".into()),
    };
    let config = Game2dSceneConfig {
        texture_cache: TextureCacheConfig2d::new(8, 128 * 1024 * 1024, 128 * 1024 * 1024)?,
        draw_budget: DrawBudget2d::new(1, 256 * 256 * 8, 4096)?,
        ..Default::default()
    };
    let mut scene = WorldScene2d::from_bundle(&read(Path::new(&path))?, [1.; 2], config)?;
    let names = scene
        .manifest()
        .levels
        .iter()
        .map(|f| f.id.clone())
        .collect::<Vec<_>>();
    let transfers = verify_transfers(&mut scene)?;
    println!(
        "levels={} steps={:?} transfers={transfers}",
        names.len(),
        scene.plan().steps()
    );
    if gpu {
        let mut renderer = OffscreenRenderer::new(960, 640)?;
        scene.activate(&names[0])?;
        let (first, _) = capture(&mut renderer, &mut scene)?;
        for name in &names[1..] {
            scene.activate(name)?;
            if capture(&mut renderer, &mut scene)?.1 != 0 {
                return Err("unexpected re-upload".into());
            }
        }
        scene.activate(&names[0])?;
        let (back, uploaded) = capture(&mut renderer, &mut scene)?;
        if uploaded != 0 || first != back {
            return Err("returning to the same floor changed its pixels or uploads".into());
        }
        println!("return_pixels=identical");
    }
    Ok(())
}
