//! Запустите из корня проекта с аргументом build, затем отдельно с load.
//! Второй процесс получает только maps.ypack и дескрипторы текстур от хоста.
//! Режим memory читает те же входные файлы и собирает пакет без записи на диск.

use std::{
    env,
    error::Error,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use yuyib_2d::{Texture, TextureSize};
use yuyib_assets::{
    Assets, CookCache, ImportSource, YPackDecodeLimits, YPackEntry, decode_ypack_with_limits,
    encode_ypack, write_ypack,
};
use yuyib_tiled::{
    TiledImportLimits, TiledRegion,
    cook::{MapSelection, cook_map, cook_map_cached, decode_artifact},
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const MAX_PACK: usize = 64 * 1024;
const PACK_LIMITS: YPackDecodeLimits = YPackDecodeLimits {
    max_index_bytes: 16 * 1024,
    max_entries: 4,
    max_artifact_bytes: 48 * 1024,
};

// В этом примере хост предоставляет тестовые буферы RGBA и размеры без окна и GPU.
const IMAGES: [(&str, u32, u32); 5] = [
    ("ground.png", 16, 16),
    ("signs.png", 28, 10),
    ("atlas.png", 16, 8),
    ("a.png", 20, 10),
    ("b.png", 8, 16),
];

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

fn prepare(cache: Option<&CookCache>) -> Result<Vec<YPackEntry>> {
    let fixtures = Path::new("crates/yuyib-tiled/tests/fixtures");
    let limits = TiledImportLimits::default();
    let document = |name| read(&fixtures.join(name), limits.max_manifest_bytes);
    let tsx = document("objects/signs.tsx")?;
    let tsj = document("objects/signs.tsj")?;
    let level = document("cook/Lab.ldtkl")?;
    let pixels = IMAGES.map(|(_, w, h)| vec![255; (w * h * 4) as usize]);
    let mut inputs = vec![
        ImportSource::new("signs.tsx", &tsx),
        ImportSource::new("signs.tsj", &tsj),
        ImportSource::new("Lab.ldtkl", &level),
    ];
    for ((uri, _, _), image) in IMAGES.iter().zip(&pixels) {
        inputs.push(ImportSource::new(uri, image));
    }

    let mut entries = Vec::new();
    for (name, selection) in [
        ("objects/trail.tmx", MapSelection::Tiled),
        ("objects/trail.tmj", MapSelection::Tiled),
        ("cook/atlas.ldtk", MapSelection::Ldtk(Some("Lab"))),
        (
            "cook/window.tmj",
            MapSelection::Region(TiledRegion::new([-2, -1], [3, 2])),
        ),
    ] {
        let bytes = document(name)?;
        let source = ImportSource::new(name, &bytes);
        let cooked = match cache {
            Some(cache) => cook_map_cached(cache, source, selection, &inputs, limits)?,
            None => cook_map(source, selection, &inputs, limits)?,
        };
        let artifact = cooked.artifact;
        println!(
            "{name} hit={} bytes={}",
            cooked.cache_hit,
            artifact.bytes.len()
        );
        entries.push(YPackEntry {
            relative_path: artifact.manifest.key.relative_path(),
            artifact,
        });
    }
    Ok(entries)
}

fn build(dir: &Path) -> Result<()> {
    let cache = CookCache::new(dir.join("cache"));
    let entries = prepare(Some(&cache))?;
    write_ypack(dir.join("maps.ypack"), &entries)?;
    Ok(())
}

fn load(dir: &Path) -> Result<()> {
    bind_pack(&read(&dir.join("maps.ypack"), MAX_PACK)?)
}

fn bind_pack(bytes: &[u8]) -> Result<()> {
    if bytes.len() > MAX_PACK {
        return Err("example pack exceeds 64 KiB".into());
    }
    let entries = decode_ypack_with_limits(bytes, PACK_LIMITS)?;
    if entries.len() != 4 {
        return Err("expected four maps".into());
    }
    let mut textures = Assets::<Texture>::new();
    let mut handles = Vec::new();
    for (uri, w, h) in IMAGES {
        handles.push((
            uri,
            [w, h],
            textures.insert(Texture::new(TextureSize::new(w, h)?)),
        ));
    }
    let mut maps = Vec::new();
    for entry in entries {
        if entry.relative_path != entry.artifact.manifest.key.relative_path() {
            return Err("unexpected pack key".into());
        }
        let map = decode_artifact(&entry.artifact)?;
        let mut bindings = Vec::new();
        for atlas in map.tilesets() {
            let &(uri, _, handle) = handles
                .iter()
                .find(|(uri, size, _)| {
                    *uri == atlas.image_uri() && *size == atlas.image_pixel_size()
                })
                .ok_or("missing texture or wrong dimensions")?;
            bindings.push((uri, handle));
        }
        maps.push(map.bind_textures_with_world_tile_size(&bindings, [16., 8.])?);
    }

    let [tmx, json, lab, window] = maps.as_slice() else {
        return Err("expected four maps".into());
    };
    if tmx != json
        || lab.collision().solid() != [false, true, true, false]
        || lab.tile_maps().get(1).map(|layer| layer.position) != Some([-6., 5.])
        || window.tile_origin() != [-2, -1]
        || window.tile_map().region_animations().len() != 1
    {
        return Err("unexpected bound maps".into());
    }
    let objects = tmx
        .object_layers()
        .first()
        .ok_or("missing markers")?
        .objects();
    let [route, sign, _] = objects else {
        return Err("missing route or sign".into());
    };
    let path: Vec<_> = tmx
        .object_world_polyline(route)
        .ok_or("missing route")?
        .collect();
    let draw = tmx
        .tile_object_sprite(sign, 1)
        .ok_or("missing sprite")?
        .to_draw();
    if path.len() != 3 || draw.position != [36., 11.25] {
        return Err("invalid object geometry".into());
    }
    println!(
        "bound={} path={path:?} sprite={:?} origin={:?}",
        maps.len(),
        draw.position,
        window.tile_origin()
    );
    Ok(())
}

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let command = args.next();
    let output = args.next().map(PathBuf::from);
    if args.next().is_some() {
        return Err("unexpected extra arguments".into());
    }
    let dir = output
        .as_deref()
        .unwrap_or(Path::new("target/tiled-map-example"));
    match command.as_deref().and_then(|v| v.to_str()) {
        Some("build") => build(dir),
        Some("load") => load(dir),
        Some("memory") if output.is_none() => {
            let bytes = encode_ypack(&prepare(None)?)?;
            bind_pack(&bytes)
        }
        None if command.is_none() => {
            build(dir)?;
            load(dir)
        }
        _ => Err("expected memory, build [output] or load [output]".into()),
    }
}
