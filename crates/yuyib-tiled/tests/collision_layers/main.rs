//! Public collision policy across authoring formats, YMAP and texture binding.

mod budget;
mod region;
mod validation;

use yuyib_2d::{Texture, TextureSize};
use yuyib_assets::{Assets, ImportSource};
use yuyib_game_2d::{TileFlip2d, TileNavGrid2d};
use yuyib_tiled::{
    ImportedTiledMap, TiledCollisionLayerError as Failure, TiledCollisionStats2d, TiledMapImporter,
    cook::{decode_map, encode_map},
};

const TMX: &[u8] = include_bytes!("../fixtures/collision/layers.tmx");
const JSON: &[u8] = include_bytes!("../fixtures/collision/layers.tmj");

fn import(data: &[u8]) -> ImportedTiledMap {
    TiledMapImporter::default()
        .import_map(ImportSource::new("layers", data))
        .unwrap()
        .asset
}

fn blocked(map: &ImportedTiledMap) -> Vec<usize> {
    map.solid()
        .iter()
        .enumerate()
        .filter_map(|(i, &cell)| cell.then_some(i))
        .collect()
}

#[test]
fn raw_tmx_and_json_match_cooked_maps_before_and_after_binding() {
    let source = import(TMX);
    assert_eq!(blocked(&source), [8, 17]);
    assert_eq!(source, import(JSON));
    assert_eq!(source.tilesets()[1].region_base(), 2);
    assert_eq!(source.visual_layers()[1].cells()[2], Some(0));
    assert_eq!(source.visual_layers()[1].cells()[8], Some(2));
    assert_eq!(source.visual_layers()[1].cells()[10], Some(3));
    let bytes = encode_map(&source).unwrap();
    let mut textures = Assets::new();
    let first = textures.insert(Texture::new(TextureSize::new(16, 16).unwrap()));
    let second = textures.insert(Texture::new(TextureSize::new(8, 32).unwrap()));
    let bind = |map: ImportedTiledMap| {
        map.bind_textures_with_world_tile_size(
            &[("walls.png", second), ("base.png", first)],
            [2., 5.],
        )
        .unwrap()
    };
    let plain = bind(source.clone());
    let nav = TileNavGrid2d::from_collision(source.grid(), plain.collision()).unwrap();
    assert_eq!(nav.find_path([0, 0], [5, 0]).unwrap().len(), 6);

    for mut map in [import(TMX), import(JSON), decode_map(&bytes).unwrap()] {
        let mask_ptr = map.solid().as_ptr();
        let stats = map.apply_collision_layers("walls", Some("FLOOR")).unwrap();
        assert_eq!(
            stats,
            TiledCollisionStats2d {
                wall_cells: 3,
                missing_floor_cells: 2,
                added_solid_cells: 3,
                solid_cells: 5
            }
        );
        assert_eq!(blocked(&map), [2, 7, 8, 10, 17]);
        assert_eq!(mask_ptr, map.solid().as_ptr());
        let again = map.apply_collision_layers("Walls", Some("floor")).unwrap();
        assert_eq!(
            again,
            TiledCollisionStats2d {
                added_solid_cells: 0,
                ..stats
            }
        );
        assert_eq!(map.visual_layers(), source.visual_layers());
        assert_eq!(map.tilesets(), source.tilesets());
        assert_eq!(map.object_layers(), source.object_layers());
        assert_eq!(map.tile_animations(), source.tile_animations());

        assert_eq!(decode_map(&encode_map(&map).unwrap()).unwrap(), map);
        let bound = bind(map);
        assert_eq!(plain.tile_maps(), bound.tile_maps());
        assert_eq!(plain.object_layers(), bound.object_layers());
        let wall = &bound.tile_maps()[1];
        assert_eq!(
            wall.flips()[2],
            TileFlip2d::from_tiled_gid_flags(0xe000_0001)
        );
        assert!(wall.flips()[8].horizontal);
        assert!(wall.flips()[10].vertical);
        assert_eq!(wall.regions()[0].texture(), first);
        assert_eq!(wall.regions()[2].texture(), second);
        assert_eq!(wall.region_animations().len(), 1);
        let nav = TileNavGrid2d::from_collision(source.grid(), bound.collision()).unwrap();
        let path = nav.find_path([0, 0], [5, 0]).unwrap();
        assert_eq!(path.windows(2).count(), 9);
        assert!(path.iter().all(|&tile| nav.is_walkable(tile)));
        assert!(nav.find_path([0, 0], [1, 1]).is_none());
    }
    assert_eq!(blocked(&decode_map(&bytes).unwrap()), [8, 17]);
    assert_eq!(encode_map(&source).unwrap(), bytes);
}

#[test]
fn floor_is_optional_and_selection_does_not_infer_roles_from_image_or_order() {
    let mut map = import(TMX);
    let stats = map.apply_collision_layers("Walls", None).unwrap();
    assert_eq!(stats.missing_floor_cells, 0);
    assert_eq!(stats.added_solid_cells, 2);
    assert_eq!(blocked(&map), [2, 8, 10, 17]);
    let custom = std::str::from_utf8(TMX)
        .unwrap()
        .replace("name=\"Walls\"", "name=\"Barrier\"")
        .replace("name=\"floor\"", "name=\"Platform\"");
    let mut other = import(custom.as_bytes());
    assert_eq!(
        other.apply_collision_layers("walls", None),
        Err(Failure::MissingVisibleLayer("walls".into()))
    );
    other
        .apply_collision_layers("Barrier", Some("Platform"))
        .unwrap();
    assert_eq!(blocked(&other), [2, 7, 8, 10, 17]);
}

#[test]
fn survey_route_lengths_match_on_the_reference_tmx_and_neutral_ymap() {
    let source = import(include_bytes!("../../../../tools/maps/examples/survey.tmx"));
    assert_eq!(source.grid(), [26, 18]);
    assert!(!source.solid().iter().any(|&cell| cell));
    let bytes = encode_map(&source).unwrap();
    let mut textures = Assets::new();
    let atlas = textures.insert(Texture::new(TextureSize::new(64, 32).unwrap()));
    for mut map in [source, decode_map(&bytes).unwrap()] {
        let stats = map.apply_collision_layers("walls", Some("floor")).unwrap();
        assert_eq!(stats.solid_cells, 144);
        assert_eq!(stats.missing_floor_cells, 0);
        let grid = map.grid();
        let bound = map.bind_texture(atlas).unwrap();
        let nav = TileNavGrid2d::from_collision(grid, bound.collision()).unwrap();
        for (start, end, steps) in [([3, 14], [22, 14], 29), ([3, 3], [21, 3], 28)] {
            let path = nav.find_path(start, end).unwrap();
            assert_eq!(path.first(), Some(&start));
            assert_eq!(path.last(), Some(&end));
            assert_eq!(path.windows(2).count(), steps);
        }
    }
}
