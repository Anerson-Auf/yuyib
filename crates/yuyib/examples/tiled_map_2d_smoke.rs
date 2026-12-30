//! Headless M7 smoke: Tiled JSON/TMX → `TileMap2d` (embedded + external `.tsj`/`.tsx`).
//!
//! ```text
//! cargo run -p yuyib --no-default-features --example tiled_map_2d_smoke --features two-d
//! ```

use std::{
    error::Error,
    time::{Duration, Instant},
};

use yuyib::{
    assets::{Assets, ImportSource, ImporterRegistry},
    image::{DecodePolicy, decode_bytes},
    tiled::{
        ExternalTilesetBytes, ImportedTiledMap, TiledMapImporter, TiledRegion, TiledStreamConfig,
        register_tiled_map_importer,
    },
    two_d::{Texture, TextureHandle},
};

/// Same 32×16 four-cell atlas used by early 2D playgrounds.
const DEMO_ATLAS_PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 32, 0, 0, 0, 16, 8, 6,
    0, 0, 0, 119, 0, 125, 89, 0, 0, 0, 50, 73, 68, 65, 84, 120, 218, 99, 120, 233, 154, 240, 31,
    31, 230, 184, 121, 13, 47, 254, 127, 49, 13, 47, 78, 171, 123, 133, 23, 51, 140, 58, 96, 212,
    1, 163, 14, 24, 117, 192, 168, 3, 70, 29, 48, 234, 128, 129, 118, 0, 0, 53, 115, 162, 204, 4,
    161, 251, 150, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

const MAP_JSON: &str = include_str!("fixtures/tiled_unit_room.json");
const MAP_TMX: &str = include_str!("fixtures/tiled_unit_room.tmx");
const EXTERNAL_MAP_JSON: &str = include_str!("fixtures/tiled_external_tileset_room.json");
const EXTERNAL_TILESET_JSON: &str = include_str!("fixtures/demo_atlas.tsj");
const EXTERNAL_MAP_TMX: &str = include_str!("fixtures/tiled_external_tileset_room.tmx");
const EXTERNAL_TILESET_TSX: &str = include_str!("fixtures/demo_atlas.tsx");

const WORLD_JSON: &str = r#"{
  "type":"map","infinite":true,"orientation":"orthogonal","width":0,"height":0,
  "tilewidth":8,"tileheight":16,"tilesets":[{"firstgid":1,"source":"demo_atlas.tsj"}],
  "layers":[{"type":"group","offsetx":8,"layers":[{"type":"group","offsety":16,"layers":[
    {"type":"tilelayer","name":"ground","chunks":[
      {"x":-4,"y":-2,"width":3,"height":2,"data":[1,3,1,1,0,2]},
      {"x":-1,"y":-1,"width":1,"height":1,"data":[4]},
      {"x":1000000,"y":1000000,"width":1,"height":1,"data":[3]}]},
    {"type":"tilelayer","name":"collision","visible":false,
     "chunks":[{"x":-1,"y":-2,"width":1,"height":1,"data":[1]}]},
    {"type":"objectgroup","name":"markers","objects":[{"name":"spawn","x":-20,"y":-24,"point":true}]}
  ]}]}]
}"#;

const WORLD_TMX: &str = r#"<map infinite="1" orientation="orthogonal" width="0" height="0" tilewidth="8" tileheight="16">
  <tileset firstgid="1" source="demo_atlas.tsx"/>
  <group offsetx="8"><group offsety="16">
    <layer name="ground"><data encoding="csv">
      <chunk x="-4" y="-2" width="3" height="2">1,3,1,1,0,2</chunk>
      <chunk x="-1" y="-1" width="1" height="1">4</chunk>
      <chunk x="1000000" y="1000000" width="1" height="1">3</chunk>
    </data></layer>
    <layer name="collision" visible="0"><data encoding="csv">
      <chunk x="-1" y="-2" width="1" height="1">1</chunk>
    </data></layer>
    <objectgroup name="markers"><object name="spawn" x="-20" y="-24"><point/></object></objectgroup>
  </group></group>
</map>"#;

fn check_infinite_region(texture: TextureHandle) -> Result<(), Box<dyn Error>> {
    let importer = TiledMapImporter::default();
    let region = TiledRegion::new([-2, -1], [3, 2]);
    let json = importer.import_region_with_external_tilesets(
        ImportSource::new("world.tmj", WORLD_JSON.as_bytes()),
        region,
        &[ExternalTilesetBytes::new(
            "demo_atlas.tsj",
            EXTERNAL_TILESET_JSON.as_bytes(),
        )],
    )?;
    let tmx = importer.import_region_with_external_tilesets(
        ImportSource::new("world.tmx", WORLD_TMX.as_bytes()),
        region,
        &[ExternalTilesetBytes::new(
            "demo_atlas.tsx",
            EXTERNAL_TILESET_TSX.as_bytes(),
        )],
    )?;
    if json.asset != tmx.asset || json.dependencies.len() != 2 || tmx.dependencies.len() != 2 {
        return Err("infinite TMX/JSON region or tileset dependency mismatch".into());
    }
    check_camera_stream(texture, &json.asset)?;
    let map = json.asset;
    if map.cells() != [Some(2), Some(0), None, None, Some(1), Some(3)]
        || map.solid() != [true, false, true, false, false, false]
    {
        return Err("unexpected region cells or collision".into());
    }
    let bound = map.bind_texture_with_world_tile_size(texture, [32.0, 32.0])?;
    let spawn = bound
        .object_layers()
        .first()
        .and_then(|layer| layer.objects().first())
        .ok_or("missing region spawn")?;
    if bound.tile_origin() != region.origin
        || bound.tile_map().grid() != region.size
        || spawn.name() != "spawn"
        || bound.object_world_rect(spawn).0 != [16.0, 16.0]
    {
        return Err("region origin, grid or spawn mismatch after binding".into());
    }
    Ok(())
}

fn check_camera_stream(
    texture: TextureHandle,
    reference: &ImportedTiledMap,
) -> Result<(), Box<dyn Error>> {
    let config = TiledStreamConfig {
        cache_bytes: 32,
        margin_tiles: [0, 0],
    };
    let mut stream = TiledMapImporter::default().stream_with_external_tilesets(
        ImportSource::new("world.tmx", WORLD_TMX.as_bytes()),
        config,
        &[ExternalTilesetBytes::new(
            "demo_atlas.tsx",
            EXTERNAL_TILESET_TSX.as_bytes(),
        )],
    )?;
    // Slide right, teleport to a distant island, then return to the original spawn.
    for (origin, hits, unloaded, evictions) in [
        ([-2, -1], 0, 0, 0),
        ([0, -1], 2, 1, 0),
        ([1_000_001, 1_000_001], 0, 2, 1),
        ([-2, -1], 2, 1, 1),
    ] {
        let center = [
            f64::from(origin[0]) * 32.0 + 48.0,
            f64::from(origin[1]) * 32.0 + 32.0,
        ];
        if !stream.update_camera(center, [96.0, 64.0], [32.0, 32.0])? {
            return Err("unexpected camera window reuse".into());
        }
        // Only the headless driver waits. In a game poll once per frame.
        let deadline = Instant::now() + Duration::from_secs(10);
        let frame = loop {
            if let Some(frame) = stream.try_next()? {
                break frame;
            }
            if Instant::now() >= deadline {
                return Err("Tiled worker timed out".into());
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        let stats = frame.stats;
        if stats.indexed_chunks != 4
            || stats.cache_bytes > config.cache_bytes
            || stats.cache_hits != hits
            || stats.unloaded_chunks != unloaded
            || stats.evictions != evictions
        {
            return Err(format!("unexpected cache state at {origin:?}: {stats:?}").into());
        }
        let map = frame.output.asset;
        if origin == reference.tile_origin() && &map != reference {
            return Err("streamed and direct map snapshots differ".into());
        }
        let bound = map.bind_texture_with_world_tile_size(texture, [32.0, 32.0])?;
        if bound.tile_origin() != origin || bound.tile_map().grid() != [3, 2] {
            return Err("stale camera snapshot".into());
        }
        println!(
            "camera={origin:?} active={} loaded={} unloaded={} hits={} evictions={} cache_bytes={}",
            stats.active_chunks,
            stats.loaded_chunks,
            stats.unloaded_chunks,
            stats.cache_hits,
            stats.evictions,
            stats.cache_bytes
        );
    }
    stream.shutdown()?;
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut registry = ImporterRegistry::<ImportedTiledMap>::default();
    register_tiled_map_importer(&mut registry)?;
    let imported = registry.import(ImportSource::new(
        "fixtures/tiled_unit_room.json",
        MAP_JSON.as_bytes(),
    ))?;

    let map = &imported.asset;
    if map.grid() != [4, 3] {
        return Err(format!("unexpected grid {:?}", map.grid()).into());
    }
    if map.visual_layer() != "ground" {
        return Err(format!("unexpected layer {}", map.visual_layer()).into());
    }
    if imported.dependencies.len() != 1 || imported.dependencies[0].uri != "demo_atlas.png" {
        return Err("expected demo_atlas.png dependency".into());
    }

    let solid_count = map.solid().iter().filter(|&&s| s).count();
    if solid_count != 10 || map.solid()[5] {
        return Err(format!("collision looks wrong: solid_count={solid_count}").into());
    }
    if map.object_layers().len() != 1 || map.object_layers()[0].objects().len() != 2 {
        return Err(format!(
            "expected 1 object layer with 2 objects, got {} layers",
            map.object_layers().len()
        )
        .into());
    }
    let spawn = &map.object_layers()[0].objects()[0];
    if spawn.class() != "player_spawn" {
        return Err(format!("unexpected spawn class {}", spawn.class()).into());
    }
    let portal = &map.object_layers()[0].objects()[1];
    if portal.class() != "portal" {
        return Err(format!("unexpected portal class {}", portal.class()).into());
    }

    let tmx = TiledMapImporter::default().import_map(ImportSource::new(
        "fixtures/tiled_unit_room.tmx",
        MAP_TMX.as_bytes(),
    ))?;
    if tmx.asset.grid() != [4, 3] || tmx.asset.cells() != map.cells() {
        return Err("tmx import mismatch vs json room".into());
    }

    let image = decode_bytes(DEMO_ATLAS_PNG, DecodePolicy::default())?;
    let mut textures = Assets::<Texture>::new();
    let texture = textures.insert(image.texture().clone());
    let bound = imported
        .asset
        .bind_texture_with_world_tile_size(texture, [32.0, 32.0])?;
    let (tile_maps, _collision, objects) = bound.into_parts();
    if tile_maps.len() != 1 || tile_maps[0].grid() != [4, 3] {
        return Err("bound tile map grid mismatch".into());
    }
    if objects.len() != 1 {
        return Err("bound map dropped object layers".into());
    }

    let external = TiledMapImporter::default().import_map_with_external_tilesets(
        ImportSource::new(
            "fixtures/tiled_external_tileset_room.json",
            EXTERNAL_MAP_JSON.as_bytes(),
        ),
        &[ExternalTilesetBytes::new(
            "demo_atlas.tsj",
            EXTERNAL_TILESET_JSON.as_bytes(),
        )],
    )?;
    if external.asset.grid() != [4, 3] || external.asset.image_uri() != "demo_atlas.png" {
        return Err("external tileset import mismatch".into());
    }
    if external.dependencies.len() != 2
        || external.dependencies[0].uri != "demo_atlas.tsj"
        || external.dependencies[1].uri != "demo_atlas.png"
    {
        return Err(format!(
            "expected tsj+image deps, got {:?}",
            external
                .dependencies
                .iter()
                .map(|dep| dep.uri.as_str())
                .collect::<Vec<_>>()
        )
        .into());
    }

    let external_tsx = TiledMapImporter::default().import_map_with_external_tilesets(
        ImportSource::new(
            "fixtures/tiled_external_tileset_room.tmx",
            EXTERNAL_MAP_TMX.as_bytes(),
        ),
        &[ExternalTilesetBytes::new(
            "demo_atlas.tsx",
            EXTERNAL_TILESET_TSX.as_bytes(),
        )],
    )?;
    if external_tsx.asset.grid() != [4, 3] || external_tsx.dependencies[0].uri != "demo_atlas.tsx" {
        return Err("external tsx import mismatch".into());
    }

    check_infinite_region(texture)?;
    println!(
        "tiled_map_2d_smoke OK: grid=4x3 layer=ground solid_tiles={solid_count} objects={} external_tsj=ok tmx=ok tsx=ok region=3x2 origin=(-2,-1) spawn=(16,16)",
        objects[0].objects().len()
    );
    Ok(())
}
