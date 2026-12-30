//! `build [output [fixtures]]` собирает два внешних этажа с PNG.
//! `load [output]` открывает только `atlas-floors.ypack`, в том числе без импортёров.

#[path = "../tests/support/world_atlases.rs"]
mod demo;
#[path = "../tests/support/input.rs"]
mod input;
#[cfg(feature = "source-import")]
#[path = "../tests/support/publish.rs"]
mod publish;

use input::{Result, read};
#[cfg(feature = "source-import")]
use std::path::Path;
use std::{env, path::PathBuf};
use yuyib_assets::YPackDecodeLimits;
use yuyib_tiled::cook::{atlas::AtlasLimits, world::LdtkAtlasWorldPack};

const FILE: &str = "atlas-floors.ypack";

#[cfg(feature = "source-import")]
fn build(dir: &Path, fixtures: &Path) -> Result<String> {
    use yuyib_assets::ImportSource;
    use yuyib_tiled::{
        TiledImportLimits,
        cook::{
            atlas::MAX_PNG_BYTES,
            world::{MAX_WORLD_DOCUMENT_BYTES, cook_ldtk_world_with_atlases},
        },
    };

    let level = |name| read(&fixtures.join("world").join(name), MAX_WORLD_DOCUMENT_BYTES);
    let png = |name| read(&fixtures.join("chunk-atlases").join(name), MAX_PNG_BYTES);
    let source = level("atlas-floors.ldtk")?;
    let lower = level("Lower.ldtkl")?;
    let upper = level("UpperAtlas.ldtkl")?;
    let wide = png("wide.png")?;
    let tall = png("tall.png")?;
    let bytes = cook_ldtk_world_with_atlases(
        ImportSource::new("atlas-floors.ldtk", &source),
        &[
            ImportSource::new("Lower.ldtkl", &lower),
            ImportSource::new("UpperAtlas.ldtkl", &upper),
            ImportSource::new("../chunk-atlases/wide.png", &wide),
            ImportSource::new("../chunk-atlases/tall.png", &tall),
        ],
        TiledImportLimits::default(),
    )?;
    let summary = verify(&bytes)?;
    publish::publish(dir, FILE, &bytes)?;
    Ok(summary)
}

fn verify(bytes: &[u8]) -> Result<String> {
    let limits = YPackDecodeLimits {
        max_index_bytes: 16 * 1024,
        max_entries: 5,
        max_artifact_bytes: 16 * 1024,
    };
    let images = AtlasLimits {
        max_images: 2,
        max_png_bytes: 1024,
        max_pixels: 318,
    };
    let pack = LdtkAtlasWorldPack::open_with_limits(bytes, limits, images)?;
    let draws = demo::transitions(&pack)?;
    let png_bytes: usize = pack.atlases.images().iter().map(|a| a.png.len()).sum();
    Ok(format!(
        "floors={} images={} png_bytes={png_bytes} paths=[8, 4] draws={draws:?} restored=true",
        pack.world.layout().levels.len(),
        pack.atlases.images().len()
    ))
}

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let command = args.next();
    let dir = args
        .next()
        .map_or_else(|| PathBuf::from("target/ldtk-atlases"), PathBuf::from);
    let summary = match command.as_deref().and_then(|v| v.to_str()) {
        #[cfg(feature = "source-import")]
        Some("build") => {
            let fixtures = args.next().map(PathBuf::from);
            if args.next().is_some() {
                return Err("expected build [output [fixtures]]".into());
            }
            build(
                &dir,
                fixtures
                    .as_deref()
                    .unwrap_or(Path::new("crates/yuyib-tiled/tests/fixtures")),
            )
        }
        #[cfg(not(feature = "source-import"))]
        Some("build") => return Err("build requires source-import".into()),
        Some("load") if args.next().is_none() => verify(&read(&dir.join(FILE), 64 * 1024)?),
        _ => return Err("expected build [output [fixtures]] or load [output]".into()),
    }?;
    println!("{summary}");
    Ok(())
}
