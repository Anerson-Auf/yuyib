use super::input::{Result, read};
#[path = "publish.rs"]
mod publish;
pub use publish::publish;
use std::path::Path;
use yuyib_assets::ImportSource;
use yuyib_tiled::{
    TiledImportLimits,
    cook::world::{MAX_WORLD_DOCUMENT_BYTES, cook_ldtk_world},
};

pub fn cook_floors(source: &Path) -> Result<Vec<u8>> {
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
    Ok(bytes)
}
