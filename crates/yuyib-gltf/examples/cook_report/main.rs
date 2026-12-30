//! Два запуска с общим каталогом кэша. Модель и её отчёт сверяются с прямым импортом.

use std::{env, error::Error, fs, path::Path, time::Instant};

use gltf::mesh::Mode;
use yuyib_assets::CookCache;
use yuyib_gltf::{
    ImportOptions, ImportedAsset, cook_key_for_gltf_source, decode_imported_asset,
    encode_imported_asset, import_scene_bytes_cached, import_scene_bytes_cached_at,
    import_scene_bytes_embedded, import_scene_bytes_with_base_path,
};

mod source;

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

fn rendered(asset: &ImportedAsset) -> usize {
    asset
        .model
        .meshes()
        .iter()
        .map(|mesh| mesh.primitives().len())
        .sum()
}

fn verify(asset: &ImportedAsset) -> Result<()> {
    let expected = [
        (0, 0, Mode::Points),
        (0, 1, Mode::Lines),
        (1, 1, Mode::LineLoop),
        (1, 2, Mode::LineStrip),
        (1, 3, Mode::TriangleStrip),
        (1, 4, Mode::TriangleFan),
    ];
    let report = asset.report();
    let entries = report
        .skipped_primitives()
        .iter()
        .map(|p| (p.mesh(), p.primitive(), p.mode()));
    if report.is_complete() || !entries.eq(expected) || rendered(asset) != 2 {
        return Err("Исходные индексы, режимы или число примитивов изменились".into());
    }
    Ok(())
}

fn check_cache(root: &Path, expect_hit: bool) -> Result<()> {
    let options = ImportOptions::skeletal_preview();
    let cache = CookCache::new(root);
    if !expect_hit {
        fs::create_dir(root)?;
        source::write_buffer(root)?;
    }
    for (name, bytes) in [("GLB", source::glb(0)?), ("glTF", source::external())] {
        let key = cook_key_for_gltf_source(&bytes, &options);
        if expect_hit && !root.join(key.relative_path()).is_file() {
            return Err("Сначала выполните write с новым каталогом".into());
        }

        let start = Instant::now();
        let (asset, hit) = if name == "GLB" {
            import_scene_bytes_cached(&bytes, options, &cache)?
        } else {
            import_scene_bytes_cached_at(&bytes, root, options, &cache)?
        };
        let elapsed = start.elapsed();
        if hit != expect_hit {
            return Err(format!("{name} hit={hit}, ожидалось {expect_hit}").into());
        }

        let direct = if name == "GLB" {
            import_scene_bytes_embedded(&bytes, options)?
        } else {
            import_scene_bytes_with_base_path(&bytes, root, options)?
        };
        verify(&asset)?;
        let encoded = encode_imported_asset(&direct)?;
        let disk = cache.get(&key)?.ok_or("Запись кэша отсутствует")?;
        if asset != direct || decode_imported_asset(&encoded)? != direct || disk.bytes != encoded {
            return Err("Модель, сцена или отчёт не совпали с прямым импортом".into());
        }
        println!(
            "{name} hit={hit} source_bytes={} blob_bytes={} kept={} skipped={} complete={} cache_us={:.2}",
            bytes.len(),
            encoded.len(),
            rendered(&asset),
            asset.report().skipped_primitive_count(),
            asset.report().is_complete(),
            elapsed.as_secs_f64() * 1e6,
        );
        if name == "GLB" {
            for p in asset.report().skipped_primitives() {
                println!(
                    "mesh={} primitive={} mode={:?}",
                    p.mesh(),
                    p.primitive(),
                    p.mode()
                );
            }
        }
    }
    Ok(())
}

fn bench() -> Result<()> {
    for count in [6, 65_536] {
        let source = source::glb(count - 6)?;
        let direct = import_scene_bytes_embedded(&source, ImportOptions::skeletal_preview())?;
        if direct.report().skipped_primitive_count() != count || rendered(&direct) != 2 {
            return Err("Неверное число примитивов в исходном GLB".into());
        }
        let mut encode = [0; 21];
        let mut decode = [0; 21];
        let mut size = 0;
        for (write, read) in encode.iter_mut().zip(&mut decode) {
            let start = Instant::now();
            let bytes = encode_imported_asset(&direct)?;
            *write = start.elapsed().as_nanos();
            size = bytes.len();
            let start = Instant::now();
            let asset = decode_imported_asset(&bytes)?;
            *read = start.elapsed().as_nanos();
            if asset != direct {
                return Err("Результат декодирования изменился".into());
            }
        }
        encode.sort_unstable();
        decode.sort_unstable();
        println!(
            "kept=2 skipped={count} source_bytes={} blob_bytes={size} samples=21 median_encode_ns={} median_decode_ns={}",
            source.len(),
            encode[10],
            decode[10]
        );
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let usage = "cook_report write <новый каталог> | read <каталог> | bench";
    match args.as_slice() {
        [op, root] if op == "write" || op == "read" => check_cache(Path::new(root), op == "read"),
        [op] if op == "bench" => bench(),
        [op] if op == "-h" || op == "--help" => {
            println!("{usage}");
            Ok(())
        }
        _ => Err(usage.into()),
    }
}
