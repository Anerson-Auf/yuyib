//! Готовит пакет чанков без PNG, с одним PNG (`--atlas`) или с набором (`--atlases`).
//! Пути к файлам задаёт хост. URI из карты служат только ключами.

#[path = "../tests/support/input.rs"]
mod input;
#[path = "../tests/support/publish.rs"]
mod publish;

use input::{Result, read};
use std::{
    env,
    io::Cursor,
    path::{Path, PathBuf},
    time::Instant,
};
use yuyib_assets::ImportSource;
use yuyib_tiled::{
    TiledImportLimits,
    cook::chunks::{ChunkMap, cook_chunk_atlas_pack, cook_chunk_atlases_pack, cook_chunk_pack},
};

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1).peekable();
    let multiple = args.next_if(|arg| arg == "--atlases").is_some();
    let embedded = multiple || args.next_if(|arg| arg == "--atlas").is_some();
    let output = args
        .next()
        .map_or_else(|| PathBuf::from("target/map-delivery"), PathBuf::from);
    let supplied = args.next().map(PathBuf::from);
    let path = supplied.as_deref().unwrap_or_else(|| {
        if multiple {
            Path::new("crates/yuyib-tiled/tests/fixtures/chunk-atlases/window.tmx")
        } else {
            Path::new("crates/yuyib-tiled/tests/fixtures/cook/window.tmj")
        }
    });
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("expected a UTF-8 map name")?;
    let limits = TiledImportLimits {
        max_manifest_bytes: 16 * 1024 * 1024,
        ..Default::default()
    };
    let bytes = read(path, limits.max_manifest_bytes)?;
    let mut files = Vec::new();
    let mut remaining = 64 * 1024 * 1024;
    if supplied.is_none() && multiple {
        let dir = path.parent().ok_or("missing fixture directory")?;
        for key in ["horizontal.tsx", "vertical.tsj", "tall.png", "wide.png"] {
            let data = read(&dir.join(key), remaining)?;
            remaining -= data.len();
            files.push((key.to_owned(), data));
        }
    } else if supplied.is_none() {
        let image = if embedded {
            include_bytes!("../tests/fixtures/cook/atlas.png").to_vec()
        } else {
            // Отпечаток исходного примера без встроенного PNG.
            vec![0; 16 * 8 * 4]
        };
        files.push((String::from("atlas.png"), image));
    }
    while let Some(uri) = args.next() {
        if files.len() == 128 {
            return Err("at most 128 input files".into());
        }
        let file = args
            .next()
            .ok_or("usage: pack_chunks [--atlas|--atlases] [output_dir [map [uri file]...]]")?;
        let data = read(Path::new(&file), remaining)?;
        remaining -= data.len();
        files.push((uri.into_string().map_err(|_| "expected a UTF-8 URI")?, data));
    }
    let inputs: Vec<_> = files
        .iter()
        .map(|(uri, data)| ImportSource::new(uri, data))
        .collect();
    let start = Instant::now();
    let source = ImportSource::new(name, &bytes);
    let (filename, pack) = if multiple {
        (
            "chunks-atlases.ypack",
            cook_chunk_atlases_pack(source, &inputs, limits)?,
        )
    } else if embedded {
        (
            "chunks-atlas.ypack",
            cook_chunk_atlas_pack(source, &inputs, limits)?,
        )
    } else {
        ("chunks.ypack", cook_chunk_pack(source, &inputs, limits)?)
    };
    let elapsed = start.elapsed();
    let mut reader = ChunkMap::open(Cursor::new(&pack))?;
    if reader.atlases().is_some() != embedded {
        return Err("wrong chunk atlas mode".into());
    }
    reader.verify_all()?;
    println!(
        "source_bytes={} chunks={} cook={elapsed:?}",
        bytes.len(),
        reader.chunk_count()
    );
    publish::publish(&output, filename, &pack)
}
