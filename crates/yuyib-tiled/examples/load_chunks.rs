//! Читает окна из одного `YPack`. Исходная карта и изображения не нужны.

use std::{env, fs::File, path::PathBuf, time::Instant};
use yuyib_2d::{Texture, TextureSize};
use yuyib_assets::Assets;
use yuyib_game_2d::TileNavGrid2d;
use yuyib_tiled::{
    TiledRegion,
    cook::chunks::{ChunkLimits, ChunkMap},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn arguments() -> Result<(PathBuf, TiledRegion)> {
    let mut args = env::args_os().skip(1);
    let path = args.next().map_or_else(
        || PathBuf::from("target/map-delivery/chunks.ypack"),
        PathBuf::from,
    );
    let window = if args.len() == 0 {
        TiledRegion::new([-2, -1], [3, 1])
    } else {
        if args.len() != 4 {
            return Err("usage: load_chunks [file [x y width height]]".into());
        }
        let mut next = || {
            args.next()
                .and_then(|s| s.into_string().ok())
                .ok_or("expected x y width height")
        };
        TiledRegion::new(
            [next()?.parse()?, next()?.parse()?],
            [next()?.parse()?, next()?.parse()?],
        )
    };
    Ok((path, window))
}

fn main() -> Result<()> {
    let (path, window) = arguments()?;
    let start = Instant::now();
    let mut reader = ChunkMap::open_with_limits(
        File::open(path)?,
        ChunkLimits {
            cache_bytes: 2 * 1024 * 1024,
            ..Default::default()
        },
    )?;
    println!("chunks={} open={:?}", reader.chunk_count(), start.elapsed());
    let embedded = reader.take_atlases();
    let start = Instant::now();
    let frame = reader.load(window)?;
    let elapsed = start.elapsed();
    if let Some(set) = &embedded {
        for tileset in frame.map.tilesets() {
            if set
                .get(tileset.image_uri())
                .map(|image| image.image_pixel_size)
                != Some(tileset.image_pixel_size())
            {
                return Err("window does not reference the embedded atlas".into());
            }
        }
        for image in set.images() {
            println!(
                "png_bytes={} pixels={:?}",
                image.png.len(),
                image.image_pixel_size
            );
        }
    }
    println!("first={elapsed:?} {:?}", frame.stats);
    let size = window.size.map(f64::from);
    let center = std::array::from_fn(|i| f64::from(window.origin[i]) + size[i] / 2.0);
    let start = Instant::now();
    let warm = reader.load_camera(center, size, [1.0; 2])?;
    println!("repeat={:?} {:?}", start.elapsed(), warm.stats);
    if frame.map != warm.map {
        return Err("camera and tile window disagree".into());
    }
    drop(warm);
    if let Some(x) = window.origin[0].checked_add_unsigned(window.size[0]) {
        let shifted = reader.load(TiledRegion::new([x, window.origin[1]], [1, window.size[1]]))?;
        println!("next={:?} {:?}", shifted.map.tile_origin(), shifted.stats);
    }

    // Размеров атласов достаточно, чтобы проверить привязку без GPU.
    let mut textures = Assets::new();
    let bound = if let Some(set) = embedded {
        let mut handles = Vec::new();
        for image in set.images() {
            let [w, h] = image.image_pixel_size;
            handles.push(textures.insert(Texture::new(TextureSize::new(w, h)?)));
        }
        let bindings = set.texture_bindings(&handles)?;
        println!("unique={} tilesets={}", handles.len(), bindings.len());
        frame
            .map
            .bind_textures_with_world_tile_size(&bindings, [1.0; 2])?
    } else {
        let mut handles = Vec::new();
        for atlas in frame.map.tilesets() {
            let [w, h] = atlas.image_pixel_size();
            let texture = textures.insert(Texture::new(TextureSize::new(w, h)?));
            handles.push((atlas.image_uri().to_owned(), texture));
        }
        let handles: Vec<_> = handles
            .iter()
            .map(|(uri, handle)| (uri.as_str(), *handle))
            .collect();
        frame
            .map
            .bind_textures_with_world_tile_size(&handles, [1.0; 2])?
    };
    let grid = bound.tile_map().grid();
    let nav = TileNavGrid2d::from_collision(grid, bound.collision())?;
    let blocked = bound
        .collision()
        .solid()
        .iter()
        .filter(|&&solid| solid)
        .count();
    let last = [grid[0] - 1, grid[1] - 1];
    let route = nav.find_path([0; 2], last).is_some();
    println!(
        "origin={:?} grid={grid:?} solid={blocked} route={route}",
        bound.tile_origin()
    );
    Ok(())
}
