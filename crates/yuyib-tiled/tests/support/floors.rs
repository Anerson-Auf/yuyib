use super::input::{Result, read};
use std::path::Path;
use yuyib_2d::{Texture, TextureSize};
use yuyib_assets::{Assets, YPackDecodeLimits};
use yuyib_tiled::cook::world::{LdtkWorldPack, MAX_WORLD_LEVELS, MAX_WORLD_PACK_BYTES};

const LOWER: &str = "00000000-0000-4000-8000-000000000001";
const UPPER: &str = "00000000-0000-4000-8000-000000000002";

#[expect(
    clippy::float_cmp,
    reason = "fixture positions are exactly representable whole pixels"
)]
pub fn load(dir: &Path) -> Result<()> {
    // Одна запись раскладки и по одной записи на этаж. Для привязки выбираем два.
    let limits = YPackDecodeLimits {
        max_index_bytes: 512 * 1024,
        max_entries: MAX_WORLD_LEVELS + 1,
        max_artifact_bytes: MAX_WORLD_PACK_BYTES,
    };
    let pack = LdtkWorldPack::open_with_limits(
        &read(&dir.join("floors.ypack"), MAX_WORLD_PACK_BYTES)?,
        limits,
    )
    .map_err(|error| format!("cannot load floors.ypack ({error})"))?;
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
