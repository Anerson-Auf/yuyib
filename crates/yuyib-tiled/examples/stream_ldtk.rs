//! Читает только файл `atlas-floors.ypack`, собранный примером `ldtk_atlases build`.
#[path = "support/ldtk_stream.rs"]
mod demo;

use demo::{Host, LOWER, Result, UPPER};
use std::{env, fs::File, path::PathBuf, time::Instant};
use yuyib_2d::{Texture, TextureSize};
use yuyib_assets::Assets;
use yuyib_tiled::cook::world::stream::{LdtkWorldReader, LdtkWorldStream, WorldStreamLimits};

fn transition(
    stream: &mut LdtkWorldStream<File>,
    textures: &Assets<Texture>,
    host: &mut Host,
    iids: &[&str],
) -> Result<()> {
    let start = Instant::now();
    let before = stream.stats();
    let ticket = stream.request(iids)?;
    demo::wait(stream, textures, host, ticket)?;

    let stats = stream.stats();
    if stats.resident_levels != iids.len() {
        return Err("incomplete floor transition".into());
    }
    let name = if let Some(&iid) = iids.first() {
        let active = stream.active().ok_or("missing floor")?;
        let level = active.levels.active().ok_or("missing level binding")?;
        let path = active
            .navigation(iid)?
            .find_path([0, 0], [3, 0])
            .ok_or("missing route")?;
        let length = if iid == LOWER { 8 } else { 4 };
        if level.id != iid || path.len() != length {
            return Err("wrong floor or route".into());
        }
        level.name.as_str()
    } else {
        if stream.active().is_some() || stats.resident_bytes != 0 {
            return Err("floors or images still resident".into());
        }
        "unloaded"
    };
    println!(
        "{name} levels={} read={} png_hits={} png_cached={} bytes={} elapsed={:?}",
        stats.resident_levels,
        stats.read_bytes - before.read_bytes,
        stats.atlas_hits - before.atlas_hits,
        stats.cached_atlases(),
        stats.resident_bytes,
        start.elapsed(),
    );
    Ok(())
}

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let path = args.next().map_or_else(
        || PathBuf::from("target/ldtk-atlases/atlas-floors.ypack"),
        PathBuf::from,
    );
    if args.next().is_some() {
        return Err("usage: stream_ldtk [atlas-floors.ypack]".into());
    }
    let reader = LdtkWorldReader::open(File::open(path)?)?;
    let mut textures = Assets::new();
    let mut handles = Vec::new();
    for atlas in reader.atlases() {
        let [w, h] = atlas.image_pixel_size;
        handles.push(textures.insert(Texture::new(TextureSize::new(w, h)?)));
    }
    let limits = WorldStreamLimits {
        max_bytes: 32 * 1024,
        max_idle_atlas_bytes: 1024,
    };
    let mut stream = reader.into_stream(&textures, &handles, [1.; 2], limits)?;
    #[expect(
        clippy::default_trait_access,
        reason = "TaskPoolConfig belongs to the host"
    )]
    let mut host = Host::new(Default::default())?;
    println!(
        "opening={} budget={}",
        stream.stats().opening_bytes,
        limits.max_bytes
    );
    transition(&mut stream, &textures, &mut host, &[LOWER])?;
    transition(&mut stream, &textures, &mut host, &[LOWER, UPPER])?;
    let both = stream.stats();
    transition(&mut stream, &textures, &mut host, &[UPPER])?;
    if stream.stats().read_bytes != both.read_bytes {
        return Err("prefetched transition performed I/O".into());
    }
    transition(&mut stream, &textures, &mut host, &[LOWER])?;
    transition(&mut stream, &textures, &mut host, &[UPPER])?;
    transition(&mut stream, &textures, &mut host, &[])?;
    let stats = stream.stats();
    if stats.atlas_reads != 2 || stats.level_reads != 4 || stats.peak_bytes > limits.max_bytes {
        return Err("unexpected residency or redundant read".into());
    }
    println!(
        "paths=[8, 4] peak={} png_reads={} unloaded={}",
        stats.peak_bytes, stats.atlas_reads, stats.level_unloads
    );
    Ok(())
}
