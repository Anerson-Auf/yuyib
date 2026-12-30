//! Готовит chunks.ypack из тестовой карты или переданных хостом файлов.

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
    cook::chunks::{ChunkMap, cook_chunk_pack},
};

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let output = args
        .next()
        .map_or_else(|| PathBuf::from("target/map-delivery"), PathBuf::from);
    let supplied = args.next().map(PathBuf::from);
    let path = supplied
        .as_deref()
        .unwrap_or_else(|| Path::new("crates/yuyib-tiled/tests/fixtures/cook/window.tmj"));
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
    if supplied.is_none() {
        // Для тестовой карты важен только отпечаток изображения.
        files.push((String::from("atlas.png"), vec![0; 16 * 8 * 4]));
    }
    let mut remaining = 64 * 1024 * 1024;
    while let Some(uri) = args.next() {
        if files.len() == 128 {
            return Err("at most 128 input files".into());
        }
        let file = args
            .next()
            .ok_or("usage: pack_chunks [output_dir [map [uri file]...]]")?;
        let data = read(Path::new(&file), remaining)?;
        remaining -= data.len();
        files.push((uri.into_string().map_err(|_| "expected a UTF-8 URI")?, data));
    }
    let inputs: Vec<_> = files
        .iter()
        .map(|(uri, data)| ImportSource::new(uri, data))
        .collect();
    let start = Instant::now();
    let pack = cook_chunk_pack(ImportSource::new(name, &bytes), &inputs, limits)?;
    let elapsed = start.elapsed();
    let mut reader = ChunkMap::open(Cursor::new(&pack))?;
    reader.verify_all()?;
    println!(
        "source_bytes={} chunks={} cook={elapsed:?}",
        bytes.len(),
        reader.chunk_count()
    );
    publish::publish(&output, "chunks.ypack", &pack)
}
