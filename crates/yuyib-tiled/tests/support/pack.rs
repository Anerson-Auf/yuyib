use super::input::{Result, read};
use std::{fs, io::Write, path::Path};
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

pub fn publish(dir: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    fs::create_dir_all(dir)?;
    let temp = dir.join(format!("{name}-{}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&temp)?;
    let result = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(error) = result.and_then(|()| fs::rename(&temp, dir.join(name))) {
        let _ = fs::remove_file(temp);
        return Err(error.into());
    }
    println!("{name} bytes={}", bytes.len());
    Ok(())
}
