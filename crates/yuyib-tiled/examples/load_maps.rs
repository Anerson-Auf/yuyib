//! Загрузчик получает два готовых пакета. Для сборки без импортёров укажите --no-default-features.

#[path = "../tests/support/floors.rs"]
mod floors;
#[path = "../tests/support/input.rs"]
mod input;

use input::{Result, read};
use std::{env, path::PathBuf};
use yuyib_2d::{Texture, TextureSize};
use yuyib_assets::Assets;
use yuyib_game_2d::TileNavGrid2d;
use yuyib_tiled::cook::atlas::{AtlasMap, MAX_PACK_BYTES, decode_atlas_pack};

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let dir = args
        .next()
        .map_or_else(|| PathBuf::from("target/map-delivery"), PathBuf::from);
    if args.next().is_some() {
        return Err("usage: load_maps [input]".into());
    }
    let AtlasMap { mut map, png } =
        decode_atlas_pack(&read(&dir.join("plan.ypack"), MAX_PACK_BYTES)?)
            .map_err(|error| format!("cannot load plan.ypack ({error})"))?;
    if map.grid() != [2, 1] || map.image_pixel_size() != [1, 1] || map.solid() != [false, false] {
        return Err("unexpected plan geometry or collision".into());
    }
    map.apply_collision_layers("walls", Some("floor"))?;
    // Для проверки геометрии достаточно размеров тестовой текстуры без окна и декодирования PNG.
    let mut textures = Assets::new();
    let handle = textures.insert(Texture::new(TextureSize::new(1, 1)?));
    let bound = map.bind_texture(handle)?;
    let mask = bound.collision();
    let nav = TileNavGrid2d::from_collision(bound.tile_map().grid(), mask)?;
    if mask.solid() != [false, true] || nav.find_path([0, 0], [1, 0]).is_some() {
        return Err("expected the wall to block the second cell".into());
    }
    floors::load(&dir)?;
    println!("plan=2x1 png_bytes={} solid={:?}", png.len(), mask.solid());
    Ok(())
}
