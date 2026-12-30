//! Читает только файл `atlas-floors.ypack`, собранный примером `ldtk_atlases build`.
use std::{convert::Infallible, env, fs::File, path::PathBuf, sync::mpsc, time::Instant};
use yuyib_2d::{Texture, TextureSize};
use yuyib_assets::{AssetLoader, Assets};
use yuyib_tiled::cook::world::stream::{LdtkWorldReader, LdtkWorldStream, WorldStreamLimits};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
type Host = AssetLoader<(), Infallible>;
const LOWER: &str = "00000000-0000-4000-8000-000000000001";
const UPPER: &str = "00000000-0000-4000-8000-000000000002";

fn transition(
    stream: &mut LdtkWorldStream<File>,
    textures: &Assets<Texture>,
    host: &mut Host,
    iids: &[&str],
) -> Result<()> {
    let start = Instant::now();
    let before = stream.stats();
    let mut expected = Some(stream.request(iids)?);
    while !stream.is_idle() {
        let mut event = None;
        let ready = stream.poll(textures, |job| {
            let (wake, wait) = mpsc::sync_channel(1);
            event = Some(wait);
            host.try_load("LDtk floor", move |_| {
                job();
                let _ = wake.try_send(());
                Ok(())
            })
            .map(drop)
        })?;
        // В приложении достаточно одного poll за кадр. Консоль ждёт сигнал
        // только после постановки задачи и не опрашивает очередь в цикле.
        if let Some(wait) = event {
            wait.recv()?;
        }
        if let Some(ticket) = ready {
            if expected.take() != Some(ticket) {
                return Err("wrong LDtk request".into());
            }
            for image in stream.images() {
                // На этом месте хост декодирует image.png для image.handle
                // при первой загрузке, сохраняя общую текстуру между этажами.
                if !image.png.starts_with(b"\x89PNG") || textures.get(image.handle).is_none() {
                    return Err("invalid atlas delivery".into());
                }
            }
        }
    }

    let stats = stream.stats();
    if expected.is_some() || stats.resident_levels != iids.len() {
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
