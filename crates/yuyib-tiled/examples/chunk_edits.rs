//! Два запуска с готовым `chunks-atlases.ypack`. Режим `save` пишет отдельный
//! `edits.ypack`, режим `load` проверяет правки после вытеснения страницы.

use std::{convert::Infallible, env, fs::File, path::PathBuf, sync::mpsc};
use yuyib_2d::{Texture, TextureSize};
use yuyib_assets::{AssetLoader, Assets, write_ypack};
use yuyib_game_2d::{TileFlip2d, TileNavGrid2d};
use yuyib_tiled::{
    TiledRegion,
    cook::chunks::{
        ChunkAtlasSet, ChunkLimits, ChunkMap,
        edits::{ChunkEdit, ChunkEditLimits, EditableWindow},
        stream::ChunkStream,
    },
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
type Host = AssetLoader<(), Infallible>;

const LEFT: TiledRegion = TiledRegion::new([-2, -1], [2, 1]);
const RIGHT: TiledRegion = TiledRegion::new([0, -1], [2, 1]);
const FLIP: TileFlip2d = TileFlip2d {
    horizontal: true,
    vertical: false,
    diagonal: true,
};

// Консольный хост ожидает сигнал вне кадра. В приложении достаточно одного
// poll_editable за кадр с передачей задания в существующий пул.
fn deliver(
    stream: &mut ChunkStream<File>,
    host: &mut Host,
    region: TiledRegion,
) -> Result<EditableWindow> {
    let request = stream.request(region)?;
    loop {
        let (wake, ready) = mpsc::sync_channel(1);
        let window = stream.poll_editable(|task| {
            host.try_load("edit-window", move |_| {
                task();
                let _ = wake.try_send(());
                Ok(())
            })
            .map(drop)
        })?;
        if let Some(window) = window {
            if window.request() != Some(request) {
                return Err("wrong generation or camera request".into());
            }
            return Ok(window);
        }
        ready.recv()?;
    }
}

fn check_navigation(source: &EditableWindow, atlases: &ChunkAtlasSet) -> Result<usize> {
    let mut textures = Assets::new();
    let mut handles = Vec::new();
    for image in atlases.images() {
        let [w, h] = image.image_pixel_size;
        handles.push(textures.insert(Texture::new(TextureSize::new(w, h)?)));
    }
    let bindings = atlases.texture_bindings(&handles)?;
    let map = source
        .frame()
        .map
        .clone()
        .bind_textures_with_world_tile_size(&bindings, [8.; 2])?;
    let grid = TileNavGrid2d::from_collision(map.tile_map().grid(), map.collision())?;
    if grid.find_path([0, 0], [1, 0]).is_none() {
        return Err("edited cell is still blocked".into());
    }
    Ok(bindings.len())
}

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let mode = args.next();
    let dir = args
        .next()
        .map_or_else(|| PathBuf::from("target/map-delivery"), PathBuf::from);
    let save = match mode.as_deref().and_then(|v| v.to_str()) {
        Some("save") if args.len() == 0 => true,
        Some("load") if args.len() == 0 => false,
        _ => return Err("usage: chunk_edits save|load [directory]".into()),
    };
    let base = dir.join("chunks-atlases.ypack");
    let file = dir.join("edits.ypack");
    let mut reader = ChunkMap::open_with_limits(
        File::open(&base)?,
        ChunkLimits {
            cache_bytes: 1153, // В этом примере помещается одна страница.
            ..ChunkLimits::default()
        },
    )?;
    let mut edits = reader.edits(ChunkEditLimits {
        max_edits: 32,
        max_batch: 8,
    })?;
    let mut source = reader.load_editable(LEFT)?;
    let pristine = source.frame().map.clone();
    if pristine.cells() != [Some(0), Some(2)] || pristine.solid() != [false, true] {
        return Err("expected the two-atlas example map".into());
    }
    if save {
        edits.apply_batch(&[
            ChunkEdit::Paint {
                layer: 0,
                cell: [-2, -1],
                region: 3,
                flip: FLIP,
            },
            ChunkEdit::Erase {
                layer: 0,
                cell: [-1, -1],
            },
            ChunkEdit::Solid {
                cell: [-1, -1],
                solid: false,
            },
        ])?;
    } else {
        edits.read_from(File::open(&file)?)?;
    }
    if source.apply(&edits)? != 3
        || source.frame().map.cells() != [Some(3), None]
        || source.frame().map.flips() != [FLIP, TileFlip2d::NONE]
        || source.frame().map.solid() != [false, false]
    {
        return Err("wrong edits in the visible window".into());
    }
    let atlases = reader.take_atlases().ok_or("missing atlases")?;
    let mut stream = reader.into_stream();
    #[expect(
        clippy::default_trait_access,
        reason = "TaskPoolConfig belongs to the host crate"
    )]
    let mut host = Host::new(Default::default())?;
    for (region, hits, evictions) in [(LEFT, 1, 0), (RIGHT, 0, 1), (LEFT, 0, 1), (LEFT, 1, 0)] {
        let mut window = deliver(&mut stream, &mut host, region)?;
        let stats = window.frame().stats;
        let count = window.apply(&edits)?;
        if stats.cache_hits != hits
            || stats.evictions != evictions
            || (region == LEFT && window.frame().map != source.frame().map)
            || (region == RIGHT && count != 0)
        {
            return Err("unexpected edited frame or cache state".into());
        }
        println!(
            "origin={:?} edits={count} hits={hits} evictions={evictions} read={}",
            region.origin, stats.read_bytes
        );
    }
    stream.close();
    let textures = check_navigation(&source, &atlases)?;
    source.restore_source();
    if source.frame().map != pristine {
        return Err("failed to restore the original window".into());
    }
    if save {
        if file.try_exists()? && file.canonicalize()? == base.canonicalize()? {
            return Err("save must be separate from the original map".into());
        }
        write_ypack(&file, &[edits.entry()])?;
    }
    println!(
        "records={} bytes={} textures={textures} route=ok reset=ok",
        edits.len(),
        file.metadata()?.len()
    );
    Ok(())
}
