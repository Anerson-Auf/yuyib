//! Run with cargo run --locked -p yuyib-tiled --example tiled_objects.
//! The host supplies file bytes and texture handles. No window or GPU is needed.

use std::{error::Error, fs, path::Path};

use yuyib_2d::{PixelPoint, Texture, TextureSize};
use yuyib_assets::{Assets, ImportSource};
use yuyib_tiled::{ExternalTilesetBytes, ImportedTiledMap, TiledMapImporter};

fn load(map: &str, atlas: &str) -> Result<ImportedTiledMap, Box<dyn Error>> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/objects");
    let bytes = fs::read(dir.join(map))?;
    let tileset = fs::read(dir.join(atlas))?;
    let output = TiledMapImporter::default().import_map_with_external_tilesets(
        ImportSource::new(map, &bytes),
        &[ExternalTilesetBytes::new(atlas, &tileset)],
    )?;
    Ok(output.asset)
}

fn main() -> Result<(), Box<dyn Error>> {
    let map = load("trail.tmj", "signs.tsj")?;
    let tmx = load("trail.tmx", "signs.tsx")?;
    if map != tmx {
        return Err("TMX and JSON objects differ".into());
    }
    let mut textures = Assets::<Texture>::new();
    let ground = textures.insert(Texture::new(TextureSize::new(16, 16)?));
    let signs = textures.insert(Texture::new(TextureSize::new(28, 10)?));
    let bound = map.bind_textures_with_world_tile_size(
        &[("ground.png", ground), ("signs.png", signs)],
        [16.0, 8.0],
    )?;

    let markers = &bound.object_layers()[0];
    let [route, sign, marker] = markers.objects() else {
        return Err("expected the route and two markers".into());
    };
    let path: Vec<_> = bound
        .object_world_polyline(route)
        .ok_or("missing route")?
        .collect();
    if path != [[-2.0, 3.625], [14.0, 3.625], [14.0, 7.625]] {
        return Err("unexpected path transform".into());
    }
    let sprite = bound.tile_object_sprite(sign, 1).ok_or("missing sign")?;
    let draw = sprite.to_draw();
    if draw.region.texture() != signs
        || draw.region.origin() != (PixelPoint { x: 15, y: 1 })
        || draw.position != [36.0, 11.25]
        || draw.size != [-12.0, 24.0]
        || draw.rotation_radians != std::f32::consts::FRAC_PI_2
    {
        return Err("unexpected sign atlas region or flip transform".into());
    }
    let pin = bound
        .tile_object_sprite(marker, 1)
        .ok_or("missing marker")?;
    if pin.region.texture() != ground || pin.position != [8.0, 4.0] {
        return Err("unexpected bottom-left anchor".into());
    }
    println!(
        "TMX/JSON OK, route={path:?}, sign={:?}, size={:?}, marker={:?}",
        draw.position, draw.size, pin.position
    );
    Ok(())
}
