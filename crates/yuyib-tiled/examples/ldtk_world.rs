//! Два запуска из корня проекта. build читает проект, load открывает только floors.ypack.
//! Текстуры предоставляет хост. Для проверки координат достаточно размеров без GPU.

use std::{
    env,
    error::Error,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

use yuyib_2d::{Texture, TextureSize};
use yuyib_assets::{Assets, ImportSource, YPackDecodeLimits};
use yuyib_tiled::{
    TiledImportLimits,
    cook::world::{
        LdtkWorldPack, MAX_WORLD_DOCUMENT_BYTES, MAX_WORLD_LEVELS, MAX_WORLD_PACK_BYTES,
        cook_ldtk_world,
    },
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const LOWER: &str = "00000000-0000-4000-8000-000000000001";
const UPPER: &str = "00000000-0000-4000-8000-000000000002";

fn read(path: &Path, max: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take((max + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > max {
        return Err(format!("{} exceeds {max} bytes", path.display()).into());
    }
    Ok(bytes)
}

fn build(dir: &Path, source: &Path) -> Result<()> {
    let document = |name| read(&source.join(name), MAX_WORLD_DOCUMENT_BYTES);
    let project = document("floors.ldtk")?;
    let lower = document("Lower.ldtkl")?;
    let upper = document("Upper.ldtkl")?;
    let bytes = cook_ldtk_world(
        ImportSource::new("floors.ldtk", &project),
        &[
            ImportSource::new("Lower.ldtkl", &lower),
            ImportSource::new("Upper.ldtkl", &upper),
            ImportSource::new("lower.png", &[0; 16 * 8 * 4]),
            ImportSource::new("upper.png", &[255; 8 * 16 * 4]),
        ],
        TiledImportLimits::default(),
    )?;

    fs::create_dir_all(dir)?;
    let temp = dir.join(format!("floors-{}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&temp)?;
    let result = file.write_all(&bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(error) = result.and_then(|()| fs::rename(&temp, dir.join("floors.ypack"))) {
        let _ = fs::remove_file(temp);
        return Err(error.into());
    }
    println!("floors.ypack bytes={}", bytes.len());
    Ok(())
}

fn load(dir: &Path) -> Result<()> {
    // Одна запись раскладки и по одной записи на этаж. Для привязки выбираем два.
    let limits = YPackDecodeLimits {
        max_index_bytes: 512 * 1024,
        max_entries: MAX_WORLD_LEVELS + 1,
        max_artifact_bytes: MAX_WORLD_PACK_BYTES,
    };
    let pack = LdtkWorldPack::open_with_limits(
        &read(&dir.join("floors.ypack"), MAX_WORLD_PACK_BYTES)?,
        limits,
    )?;
    let mut textures = Assets::new();
    let lower = textures.insert(Texture::new(TextureSize::new(16, 8)?));
    let upper = textures.insert(Texture::new(TextureSize::new(8, 16)?));
    let mut loaded = pack.bind_levels(
        &[LOWER, UPPER],
        &textures,
        &[("lower.png", lower), ("upper.png", upper)],
        [1.; 2],
    )?;
    let start = loaded.activate_at_px(LOWER, [4., 4.])?;
    let saved = loaded.active_point(start).ok_or("outside lower floor")?;

    let marker = loaded
        .layers(UPPER)
        .and_then(|l| l.objects.first())
        .and_then(|layer| layer.objects().first())
        .ok_or("missing marker")?
        .position_px();
    let entry = loaded.activate_at_px(UPPER, marker)?;
    let overlay = loaded.layers(UPPER).and_then(|l| l.additional.first());
    let path_len = |iid| -> Result<usize> {
        let path = loaded.navigation(iid)?.find_path([0, 0], [3, 0]);
        Ok(path.ok_or("no path across floor")?.len())
    };
    let paths = [path_len(LOWER)?, path_len(UPPER)?];
    if start != [-28., -4.]
        || entry != [-20., -4.]
        || overlay.map(|map| map.position) != Some([-22., -9.])
        || paths != [8, 4]
        || loaded.activate_at_px(LOWER, [32., 0.]).is_ok()
        || loaded.levels.active().is_none_or(|floor| floor.id != UPPER)
    {
        return Err("unexpected placement, path or transition".into());
    }
    let back = loaded.activate_at_px(&saved.iid, saved.local_px)?;
    if back != start {
        return Err("return point changed".into());
    }
    println!(
        "floors={} cells={} paths={paths:?} start={start:?} entry={entry:?} back={back:?}",
        pack.layout().levels.len(),
        loaded.visual_cells()
    );
    Ok(())
}

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let command = args.next();
    let dir = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/ldtk-world"));
    let source = args.next().map(PathBuf::from);
    match command.as_deref().and_then(|v| v.to_str()) {
        Some("build") if args.next().is_none() => build(
            &dir,
            source
                .as_deref()
                .unwrap_or(Path::new("crates/yuyib-tiled/tests/fixtures/world")),
        ),
        Some("load") if source.is_none() => load(&dir),
        _ => Err("expected build [output [source]] or load [output]".into()),
    }
}
