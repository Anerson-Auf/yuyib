//! Режим `--atlases` читает только `finite.ypack`. Для сборки без импортёров
//! укажите `--no-default-features`.

#[path = "../tests/support/floors.rs"]
mod floors;
#[path = "../tests/support/input.rs"]
mod input;

use input::{Result, read};
use std::{
    env,
    path::{Path, PathBuf},
};
use yuyib_2d::{PixelPoint, Texture, TextureSize};
use yuyib_assets::Assets;
use yuyib_game_2d::TileNavGrid2d;
use yuyib_tiled::cook::atlas::{
    AtlasLimits, AtlasMap, AtlasPackLimits, MAX_PACK_BYTES, MultiAtlasMap, decode_atlas_pack,
    decode_atlases_pack_with_limits,
};

fn load_atlases(dir: &Path) -> Result<()> {
    let limits = AtlasPackLimits {
        max_pack_bytes: 64 * 1024,
        max_index_bytes: 16 * 1024,
        max_map_bytes: 32 * 1024,
        max_visual_cells: 8,
        atlases: AtlasLimits {
            max_images: 2,
            max_png_bytes: 1024,
            max_pixels: 318,
        },
    };
    let bytes = read(&dir.join("finite.ypack"), limits.max_pack_bytes)?;
    let MultiAtlasMap { map, atlases } = decode_atlases_pack_with_limits(&bytes, limits)?;
    if map.grid() != [4, 2]
        || map.tilesets().len() != 2
        || !matches!(atlases.images(), [tall, wide]
            if tall.image_pixel_size == [10, 19] && wide.image_pixel_size == [16, 8])
        || map.cells() != [0, 2, 1, 3, 2, 0, 3, 1].map(Some)
        || map.solid() != [false, true, false, true, false, false, true, false]
        || atlases.image_index(0) != Some(1)
        || atlases.image_index(1) != Some(0)
    {
        return Err("unexpected finite map, tileset order or collision".into());
    }
    let mut textures = Assets::new();
    let mut handles = Vec::new();
    for image in atlases.images() {
        let [w, h] = image.image_pixel_size;
        handles.push(textures.insert(Texture::new(TextureSize::new(w, h)?)));
    }
    let bindings = atlases.texture_bindings(&handles)?;
    let bound = map.bind_textures_with_world_tile_size(&bindings, [8.; 2])?;
    let layer = bound.tile_map();
    let regions = layer.regions();
    let flags = layer.flips()[5];
    if regions[0].texture() != handles[1]
        || regions[3].texture() != handles[0]
        || regions[3].origin() != (PixelPoint { x: 1, y: 10 })
        || !(flags.horizontal && flags.vertical && flags.diagonal)
    {
        return Err("unexpected texture, margin, spacing or flips".into());
    }
    let nav = TileNavGrid2d::from_collision(layer.grid(), bound.collision())?;
    if nav.find_path([0, 0], [1, 1]).is_none() || nav.find_path([0, 0], [3, 1]).is_some() {
        return Err("unexpected route through a solid tile".into());
    }
    println!(
        "finite=4x2 bytes={} textures={} bindings=[1,0] flips=ok routes=ok",
        bytes.len(),
        handles.len()
    );
    Ok(())
}

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1).peekable();
    let multiple = args.next_if(|a| a == "--atlases").is_some();
    let dir = args
        .next()
        .map_or_else(|| PathBuf::from("target/map-delivery"), PathBuf::from);
    if args.next().is_some() {
        return Err("usage: load_maps [--atlases] [input]".into());
    }
    if multiple {
        return load_atlases(&dir);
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
