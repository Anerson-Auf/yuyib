//! Одинаковая геометрия для привязанной карты и окна из готового пакета.

mod malformed;
#[cfg(feature = "source-import")]
mod source;
mod topology;

use std::io::Cursor;
use yuyib_2d::{Texture, TextureSize};
use yuyib_assets::Assets;
use yuyib_tiled::{
    ImportedTiledMap, ImportedTiledObject2d as Object, ImportedTiledObjectLayer2d as Layer,
    TiledObjectShape2d as Shape, TiledRegion,
    contours::{Contour2d, ContourError, ContourKind, ContourLimits, ContourProblem},
    cook::{chunks::ChunkMap, decode_map, encode_map},
};

const PACK: &[u8] = include_bytes!("../fixtures/cooked-v1/contours.ypack");
const VIEW: TiledRegion = TiledRegion::new([-4, -3], [8, 6]);
const TILE: [f32; 2] = [2., 4.];
const IDENTITY: [f32; 2] = [16., 8.];
const LAYER: &str = "barriers";
const WALL: [[f32; 2]; 6] = [
    [-4., -3.],
    [2., -3.],
    [2., -1.],
    [-2., -1.],
    [-2., 3.],
    [-4., 3.],
];

fn cooked() -> ImportedTiledMap {
    ChunkMap::open(Cursor::new(PACK))
        .unwrap()
        .load(VIEW)
        .unwrap()
        .map
}

fn assemble(layers: Vec<Layer>) -> ImportedTiledMap {
    let source = cooked();
    ImportedTiledMap::assemble(
        source.grid(),
        source.tile_pixel_size(),
        source.tilesets().to_vec(),
        source.visual_layers().to_vec(),
        source.solid().to_vec(),
        layers,
    )
    .unwrap()
}

fn objects(layer: Vec<Object>) -> ImportedTiledMap {
    assemble(vec![Layer::new(LAYER, layer)])
}

fn rect() -> Object {
    Object::new("post", "", [0.; 2], [1.; 2], Vec::new())
}

fn polygon(points: &[[f32; 2]]) -> Object {
    rect().with_shape(Shape::Polygon {
        points_px: points.to_vec(),
    })
}

fn line(points: &[[f32; 2]]) -> Object {
    rect().with_shape(Shape::Polyline {
        points_px: points.to_vec(),
    })
}

#[test]
fn ypack_world_vertices_match_ymap_and_bound_map_with_hidden_divider() {
    let map = cooked();
    let shapes = map.physics_contours(LAYER, TILE).unwrap();
    let [wall, divider, post] = shapes.as_slice() else {
        panic!("three contours expected")
    };
    assert_eq!(map.tile_origin(), VIEW.origin);
    for (index, shape) in shapes.iter().enumerate() {
        assert_eq!((shape.layer_index(), shape.object_index()), (1, index));
    }
    let source = map.object_layers()[wall.layer_index()].objects();
    assert_eq!(source[wall.object_index()].name(), "corner");
    assert_eq!(source[0].position_px(), [32., 18.]);
    assert!(!source[divider.object_index()].visible());
    assert_eq!(wall.kind(), ContourKind::Polygon);
    assert_eq!(wall.vertices(), WALL);
    assert_eq!(wall.segments().len(), 6);
    assert_eq!(wall.segments().last(), Some([WALL[5], WALL[0]]));
    assert_eq!(wall.triangles().len(), 4);
    assert_eq!(wall.area(), 20.);
    assert_eq!(divider.kind(), ContourKind::Polyline);
    assert_eq!(
        divider.segments().collect::<Vec<_>>(),
        [[[4., -3.], [4., 1.]], [[4., 1.], [6., 1.]],]
    );
    assert_eq!(divider.triangle_indices().len(), 0);
    assert_eq!(divider.area(), 0.);
    assert_eq!(post.kind(), ContourKind::Rectangle);
    assert_eq!(
        post.vertices(),
        [[-6., 5.], [-4., 5.], [-4., 7.], [-6., 7.]]
    );
    assert_eq!(post.triangles().len(), 2);
    assert_eq!(post.area(), 4.);
    let restored = decode_map(&encode_map(&map).unwrap()).unwrap();
    assert_eq!(restored.physics_contours("BARRIERS", TILE).unwrap(), shapes);

    let mut textures = Assets::new();
    let texture = textures.insert(Texture::new(TextureSize::new(16, 8).unwrap()));
    let bound = map
        .bind_texture_with_world_tile_size(texture, TILE)
        .unwrap();
    assert_eq!(bound.physics_contours(LAYER).unwrap(), shapes);
    assert_eq!(
        bound
            .physics_contours_with_limits(LAYER, ContourLimits::default())
            .unwrap(),
        shapes
    );
    assert!(bound.collision().solid().iter().all(|&solid| !solid));
}

#[test]
fn moving_windows_keep_whole_world_contours_including_out_of_window_vertices() {
    let mut reader = ChunkMap::open(Cursor::new(PACK)).unwrap();
    let original = reader
        .load(VIEW)
        .unwrap()
        .map
        .physics_contours(LAYER, TILE)
        .unwrap();
    let shifted = reader.load(TiledRegion::new([-5, -4], [10, 8])).unwrap();
    assert_eq!(shifted.map.physics_contours(LAYER, TILE).unwrap(), original);
    let slice = reader.load(TiledRegion::new([0, -1], [1, 1])).unwrap();
    assert_eq!(slice.stats.active_chunks, 0);
    let only_wall = slice.map.physics_contours(LAYER, TILE).unwrap();
    assert_eq!(only_wall.len(), 1);
    assert_eq!(only_wall[0], original[0]);
    let empty = reader.load(TiledRegion::new([99; 2], [3; 2])).unwrap();
    assert_eq!(
        empty.map.physics_contours(LAYER, TILE).unwrap(),
        Vec::<Contour2d>::new()
    );
}

#[test]
fn malformed_package_never_publishes_a_contour_layer() {
    assert!(ChunkMap::open(Cursor::new(&PACK[..PACK.len() - 1])).is_err());
    let mut corrupt = PACK.to_vec();
    let index = u32::from_le_bytes(corrupt[8..12].try_into().unwrap()) as usize;
    corrupt[12 + index + 10] ^= 1;
    assert!(ChunkMap::open(Cursor::new(corrupt)).is_err());
    let mut bad = PACK.to_vec();
    *bad.last_mut().unwrap() ^= 1;
    let mut map = ChunkMap::open(Cursor::new(bad)).unwrap();
    assert!(map.load(VIEW).is_err());
}
