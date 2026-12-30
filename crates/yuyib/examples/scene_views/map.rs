//! One map for the native tile renderer and a volumetric blockout.

use super::{
    Result, floor, pack,
    route::{self, Query, Strip},
};
use std::{
    fs::{self, File},
    io::Read,
    path::Path,
};
use yuyib::{
    assets::Assets,
    ecs::prelude::{ViewMask, World},
    game_2d::{DrawBudget2d, Game2dScene, Game2dSceneConfig, Sprite2d, TextureCacheConfig2d},
    game_3d::{DirectionalLight3d, Model3d, Transform3d},
    image::{DecodePolicy, DecodedImage, decode_bytes, encode_png_rgba8},
    model::{Material, Model, ModelHandle},
    tiled::{
        ImportedTiledMap,
        cook::atlas::{MAX_PACK_BYTES, MAX_PNG_BYTES},
    },
    two_d::{PixelPoint, Texture, TextureRegion},
};

use yuyib::profile_2d::world_maps::{MAX_MARKERS, MAX_RGBA, decode_atlas, source_map};
pub(super) use yuyib::profile_2d::world_maps::{Terrain, limits};
// At 128² a wall consumes two boxes. A path visits only non-wall cells
// and needs at most one more strip than visited cells, including both pins.
// The base, slab and grid use width + height boxes, each marker another three.
const EDITOR_SIDE: usize = 128;
pub(super) const MAX_MODELS: usize =
    2 * EDITOR_SIDE * EDITOR_SIDE + 1 + 2 * EDITOR_SIDE + 3 * MAX_MARKERS;
const MARKERS: ViewMask = ViewMask::from_bits(2);

pub(super) struct Map {
    pub world: World,
    pub scene: Game2dScene,
    pub models: Assets<Model>,
    pub size: [f32; 2],
    pub white: TextureRegion,
}

pub(super) fn read_file(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err("reparse points are not supported".into());
        }
    }
    if !meta.is_file() || meta.len() > limit as u64 {
        return Err("expected a regular file within the preview size limit".into());
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err("file grew beyond the preview size limit".into());
    }
    Ok(bytes)
}

pub(super) struct Source {
    pub tmx: Vec<u8>,
    pub map: ImportedTiledMap,
    pub png: Vec<u8>,
}

pub(super) fn source(path: &Path) -> Result<Source> {
    let tmx = read_file(path, limits().max_manifest_bytes)?;
    let map = source_map(&tmx)?;
    let png = read_file(&path.with_file_name(map.image_uri()), MAX_PNG_BYTES)?;
    Ok(Source { tmx, map, png })
}

pub(super) fn read_parts(path: &Path) -> Result<(ImportedTiledMap, Vec<u8>)> {
    if pack::is_pack(path) {
        pack::read(&read_file(path, MAX_PACK_BYTES)?)
    } else {
        let Source { map, png, .. } = source(path)?;
        Ok((map, png))
    }
}

impl Map {
    pub fn load(path: &Path, route: Option<Query>) -> Result<Self> {
        let (map, png) = read_parts(path)?;
        Self::from_parts(map, &png, route)
    }

    pub(super) fn from_parts(
        map: ImportedTiledMap,
        png: &[u8],
        query: Option<Query>,
    ) -> Result<Self> {
        let terrain = Terrain::new(&map, query.is_some())?;
        let strips = match query {
            Some(query) => query.plan(&terrain.nav()?, MAX_MODELS)?,
            None => Vec::new(),
        };
        let image = decode_atlas(&map, png)?;
        Self::assemble(map, image, terrain, strips)
    }

    pub(super) fn assemble(
        map: ImportedTiledMap,
        image: DecodedImage,
        terrain: Terrain,
        route: Vec<Strip>,
    ) -> Result<Self> {
        let size = map.grid().map(|n| n as f32);
        let mut scene = Game2dScene::new(Game2dSceneConfig {
            texture_cache: TextureCacheConfig2d::new(2, MAX_RGBA + 4, MAX_RGBA + 4)?,
            draw_budget: DrawBudget2d::new(MAX_MODELS + 4, 256 * 256 * 8, 4096)?,
            ..Default::default()
        });
        scene.set_view_mask(ViewMask::from_bits(ViewMask::BASE.bits() | MARKERS.bits()));
        let mut textures = Assets::<Texture>::new();
        let texture = textures.insert(image.texture().clone());
        scene.queue_texture(texture, image)?;
        let mut world = World::new();
        let mut models = Assets::<Model>::new();
        let white = blockout(
            &map,
            terrain,
            route,
            &mut world,
            &mut models,
            &mut textures,
            &mut scene,
        )?;
        let (tiles, _, _) = map
            .bind_texture_with_world_tile_size(texture, [1.0; 2])?
            .into_parts();
        for layer in tiles {
            world.spawn(layer);
        }
        Ok(Self {
            world,
            scene,
            models,
            size,
            white,
        })
    }
}

/// Partition occupied cells into disjoint rectangles for walls and floor slabs.
pub(super) fn rectangles(mut cells: Vec<bool>, width: usize) -> Vec<[usize; 4]> {
    let mut rectangles = Vec::new();
    for start in 0..cells.len() {
        if !cells[start] {
            continue;
        }
        let x = start % width;
        let z = start / width;
        let w = cells[start..start + width - x]
            .iter()
            .take_while(|&&cell| cell)
            .count();
        let mut h = 0;
        for row in cells[start..].chunks_mut(width) {
            if row.len() < w || !row[..w].iter().all(|&cell| cell) {
                break;
            }
            row[..w].fill(false);
            h += 1;
        }
        rectangles.push([x, z, w, h]);
    }
    rectangles
}

pub(super) fn material(models: &mut Assets<Model>, rgb: [f32; 3]) -> Result<ModelHandle> {
    let mut model = Model::cube(0.5)?;
    let [r, g, b] = rgb;
    let index = model.add_material(
        Material::new()
            .with_base_color_factor([r, g, b, 1.0])
            .with_metallic_roughness(0.0, 0.9),
    )?;
    model.set_primitive_material(0, 0, index)?;
    Ok(models.insert(model))
}

fn block(world: &mut World, model: ModelHandle, center: [f32; 3], size: [f32; 3]) {
    world.spawn((
        Model3d::new(model),
        Transform3d::from_translation(center).with_scale(size),
    ));
}

fn visible_markers(map: &ImportedTiledMap, route: &[Strip]) -> Result<Vec<[f32; 2]>> {
    let [w, d] = map.grid().map(|n| n as f32);
    let [tw, th] = map.tile_pixel_size().map(|n| n as f32);
    let closed = route
        .iter()
        .filter(|s| s.mark == route::Mark::Closed)
        .map(|s| s.center.map(f32::to_bits))
        .collect::<std::collections::BTreeSet<_>>();
    let mut markers = Vec::new();
    for layer in map.object_layers().iter().filter(|l| l.visible()) {
        if layer.parallax() != [1.0; 2] {
            return Err("object layers must be aligned with the map grid".into());
        }
        for object in layer.objects() {
            let [x, y] = object.position_px();
            let [dx, dy] = object.size_px();
            let (x, z) = ((x + dx / 2.0) / tw, (y + dy / 2.0) / th);
            if (0.0..=w).contains(&x)
                && (0.0..=d).contains(&z)
                && !closed.contains(&[x.floor() + 0.5, z.floor() + 0.5].map(f32::to_bits))
            {
                markers.push([x, z]);
            }
        }
    }
    Ok(markers)
}

fn blockout(
    map: &ImportedTiledMap,
    terrain: Terrain,
    route: Vec<Strip>,
    world: &mut World,
    models: &mut Assets<Model>,
    textures: &mut Assets<Texture>,
    scene: &mut Game2dScene,
) -> Result<TextureRegion> {
    let [width, _] = map.grid();
    let (walls, coverage) = terrain.into_parts();
    let walls = rectangles(walls, width as usize);
    let markers = visible_markers(map, &route)?;
    let used = 2 * walls.len() + 3 * markers.len() + route.len();
    if markers.len() > MAX_MARKERS || used > MAX_MODELS {
        return Err("the map exceeds the 3D preview budget".into());
    }
    let parts = floor::geometry(map.grid(), coverage, MAX_MODELS - used)?;
    let base = material(models, [0.055, 0.105, 0.15])?;
    let floor = material(models, [0.135, 0.25, 0.295])?;
    let body = material(models, [0.42, 0.58, 0.60])?;
    let cap = material(models, [0.85, 0.93, 0.91])?;
    let beacon = material(models, [1.0, 0.42, 0.045])?;
    for part in parts {
        let model = if part.surface { floor } else { base };
        block(world, model, part.center, part.size);
    }
    for rect in walls {
        let [x, z, sx, sz] = rect.map(|n| n as f32);
        let (x, z) = (x + sx / 2.0, z + sz / 2.0);
        block(world, body, [x, 0.64, z], [sx, 1.28, sz]);
        block(world, cap, [x, 1.36, z], [sx, 0.16, sz]);
    }
    world.spawn(DirectionalLight3d::new(
        [-0.5, -1.0, -0.35],
        [1.0, 0.99, 0.96],
        0.98,
    )?);
    let white = decode_bytes(&encode_png_rgba8(1, 1, &[255; 4])?, DecodePolicy::default())?;
    let size = white.texture().size();
    let handle = textures.insert(white.texture().clone());
    let region = TextureRegion::new(handle, size, PixelPoint::default(), size)?;
    scene.queue_texture(handle, white)?;
    if !route.is_empty() {
        let mut materials = [None; 5];
        for strip in route {
            let [x, z] = strip.center;
            let [w, d] = strip.size;
            let (index, elevation, layer, rgb) = match strip.mark {
                route::Mark::Path => (0, 0.035, 90, [0.015, 0.99, 0.39]),
                route::Mark::Exit => (1, 0.085, 91, [0.015, 0.5, 1.0]),
                route::Mark::Arrival => (2, 0.085, 91, [0.58, 0.14, 1.0]),
                route::Mark::Closed => (3, 0.19, 102, [0.96, 0.025, 0.012]),
                route::Mark::Stripe => (4, 0.39, 103, [1.0, 0.98, 0.94]),
            };
            let model = match materials[index] {
                Some(model) => model,
                None => {
                    let model = material(models, rgb)?;
                    materials[index] = Some(model);
                    model
                }
            };
            let tint = [rgb[0], rgb[1], rgb[2], 1.0];
            let height = if strip.mark == route::Mark::Closed {
                0.36
            } else {
                0.04
            };
            block(world, model, [x, elevation, z], [w, height, d]);
            world.spawn((
                Sprite2d::new(region)
                    .with_position(strip.center)
                    .with_size(strip.size)
                    .with_layer(layer)
                    .with_tint(tint),
                MARKERS,
            ));
        }
    }
    for [x, z] in markers {
        block(world, base, [x, 0.10, z], [0.74, 0.2, 0.74]);
        block(world, beacon, [x, 0.71, z], [0.52, 1.02, 0.52]);
        block(world, beacon, [x, 1.55, z], [0.43, 0.43, 0.43]);
        for (layer, side, color) in [
            (100, 0.85, [0.01, 0.03, 0.04, 1.0]),
            (101, 0.61, [1.0, 0.44, 0.055, 1.0]),
        ] {
            world.spawn((
                Sprite2d::new(region)
                    .with_position([x, z])
                    .with_size([side; 2])
                    .with_layer(layer)
                    .with_tint(color),
                MARKERS,
            ));
        }
    }
    Ok(region)
}

#[cfg(test)]
pub(super) fn full_size_plan(walls: bool) -> Result<Map> {
    let data = (0..128 * 128)
        .map(|i| {
            if walls && (i + i / 128) % 2 == 0 {
                "2"
            } else {
                "0"
            }
        })
        .collect::<Vec<_>>()
        .join(",");
    let tmx = format!(
        r#"<map orientation="orthogonal" width="128" height="128" tilewidth="32" tileheight="32">
      <tileset firstgid="1" name="tiles" tilewidth="32" tileheight="32" tilecount="2" columns="2">
      <image source="tiles.png" width="64" height="32"/></tileset>
      <layer name="floor" width="128" height="128"><data encoding="csv">{}</data></layer>
      <layer name="walls" width="128" height="128"><data encoding="csv">{data}</data></layer>
      </map>"#,
        vec!["1"; 128 * 128].join(",")
    );
    let png = include_bytes!("../../../../tools/maps/examples/post07.png");
    let map = source_map(tmx.as_bytes())?;
    Map::from_parts(map, png, None)
}

#[cfg(test)]
mod tests {
    use yuyib::profile_2d::world_file::sibling_name;

    #[test]
    fn only_a_sibling_png_can_be_loaded_from_tmx() {
        for name in ["tiles.png", "tiles.v1.PNG", "Палуба 2.png"] {
            assert_eq!(sibling_name(name, &["png"]).unwrap(), name);
        }
        for name in [
            "a.jpg",
            "../a.png",
            r"C:\a.png",
            r"..\a.png",
            "a.png:b.png",
            "CON.png",
            "Aux .v2.png",
            "lpt3.png",
            "COM¹.png",
            "https://example.com/a.png",
        ] {
            assert!(sibling_name(name, &["png"]).is_err(), "{name}");
        }
    }
}
