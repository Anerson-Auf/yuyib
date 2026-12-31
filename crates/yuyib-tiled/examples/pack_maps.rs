//! Сборщик с исходными TMX, PNG, `LDtk` и внешними уровнями.

#[path = "../tests/support/atlas.rs"]
mod atlas;
#[path = "../tests/support/finite.rs"]
mod finite;
#[path = "../tests/support/input.rs"]
mod input;
#[path = "../tests/support/pack.rs"]
mod pack;

use input::Result;
use std::{
    env,
    path::{Path, PathBuf},
};
use yuyib_assets::ImportSource;
use yuyib_tiled::{
    TiledImportLimits, TiledMapImporter,
    cook::atlas::{cook_atlas_pack, cook_atlases_pack, decode_atlas_pack, decode_atlases_pack},
};

fn pack_atlases(output: &Path) -> Result<()> {
    let [tmx, json] = finite::maps();
    let cook = |source| cook_atlases_pack(source, &finite::inputs(), TiledImportLimits::default());
    let bytes = cook(tmx)?;
    let xml = decode_atlases_pack(&bytes)?;
    let other = decode_atlases_pack(&cook(json)?)?;
    if xml.map != other.map || xml.atlases != other.atlases {
        return Err("finite TMX and Tiled JSON differ".into());
    }
    pack::publish(output, "finite.ypack", &bytes)
}

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1).peekable();
    let multiple = args.next_if(|a| a == "--atlases").is_some();
    let output = args
        .next()
        .map_or_else(|| PathBuf::from("target/map-delivery"), PathBuf::from);
    if args.next().is_some() {
        return Err("usage: pack_maps [--atlases] [output]".into());
    }
    if multiple {
        return pack_atlases(&output);
    }

    let source = ImportSource::new("plan.tmx", atlas::TMX);
    let bytes = cook_atlas_pack(
        source,
        ImportSource::new("tiles.png", atlas::TINY_PNG),
        TiledImportLimits::default(),
    )?;
    let restored = decode_atlas_pack(&bytes)?;
    let raw = TiledMapImporter::default().import_map(source)?.asset;
    if restored.map != raw || restored.png != atlas::TINY_PNG {
        return Err("atlas pack does not match the source".into());
    }
    let floors = pack::cook_floors(Path::new("crates/yuyib-tiled/tests/fixtures/world"))?;
    pack::publish(&output, "plan.ypack", &bytes)?;
    pack::publish(&output, "floors.ypack", &floors)
}
