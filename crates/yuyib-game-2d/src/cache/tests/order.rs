use super::{
    TileChunkConfig2d, TileChunkExtractError, TileFlip2d, TileMap2d, TileQueryCache2d,
    TileViewport2d, World, atlas, extract_tiles_2d, extract_tiles_chunked_2d,
};
use crate::{Game2dScene, Sprite2d, extract_sprites};
use yuyib_render_2d::Camera2d;

fn map(layer: i32, offset: f32, period: u32) -> TileMap2d {
    const CELLS: u32 = 97 * 67;
    let tiles = (0..CELLS)
        .map(|i| (i % period == 0).then_some((i / period) % 2))
        .collect();
    let flips = (0..CELLS)
        .map(|i| TileFlip2d::from_tiled_gid_flags((i % 8) << 29))
        .collect();
    TileMap2d::new([97, 67], [2.0, 3.0], atlas(), tiles)
        .unwrap()
        .with_flips(flips)
        .unwrap()
        .with_layer(layer)
        .with_position([offset - 96.0, -99.0])
}

#[test]
fn mixed_maps_match_the_full_order_across_chunks_clipping_and_draw_limits() {
    let mut world = World::new();
    world.spawn((map(7, 0.0, 31), TileQueryCache2d::default()));
    world.spawn(map(-4, 0.25, 1));
    world.spawn(map(7, 0.5, 11));
    world.spawn((map(-4, 0.75, 1), TileQueryCache2d::default()));
    world.spawn((map(1, 0.0, 101), TileQueryCache2d::default()));
    world.spawn(map(-7, 0.0, 13).with_visible(false));
    for (origin, size) in [
        ([-100.0, -108.0], [205.0, 228.0]),
        ([-34.0, -6.0], [69.0, 104.0]),
        ([31.5, 92.5], [65.5, 4.0]),
        ([0.0, 0.0], [1.0, 1.0]),
    ] {
        let view = TileViewport2d::new(origin, size).unwrap();
        let reference = extract_tiles_2d(&mut world, view);
        for chunk in [[1, 1], [3, 5], [32, 32], [64, 7], [u32::MAX; 2]] {
            let limits = TileChunkConfig2d::new(chunk, reference.len()).unwrap();
            let ordered = extract_tiles_chunked_2d(&mut world, view, limits).unwrap();
            assert!(ordered == reference, "viewport {origin:?} chunks {chunk:?}");
        }
        let maximum = reference.len() - 1;
        let tight = TileChunkConfig2d::new([7, 9], maximum).unwrap();
        assert_eq!(
            extract_tiles_chunked_2d(&mut world, view, tight).unwrap_err(),
            TileChunkExtractError::DrawLimitExceeded { maximum }
        );
    }
}

#[test]
fn inserting_sprites_before_between_and_after_tiles_preserves_layer_ties() {
    let mut world = World::new();
    let mut scene = Game2dScene::default();
    *scene.camera_mut() = Camera2d::new([0.0; 2], 1.0);
    let view = TileViewport2d::new([-100.0; 2], [200.0; 2]).unwrap();
    let check = |world: &mut World| {
        let mut reference = extract_tiles_2d(world, view).draws().to_vec();
        for batch in extract_sprites(world).batches() {
            reference.extend_from_slice(batch.draws());
        }
        reference.sort_by_key(|d| d.layer);
        let snapshot = scene.extract_snapshot(world, [200; 2]).unwrap();
        assert_eq!(snapshot.draws().len(), reference.len());
        for (i, (actual, expected)) in snapshot.draws().iter().zip(&reference).enumerate() {
            assert_eq!(actual, expected, "sprite or tile at index {i}");
        }
    };
    check(&mut world);
    let sprite = Sprite2d::new(atlas()[1]).with_tint([0.5, 0.7, 0.8, 0.4]);
    world.spawn(sprite.with_layer(4));
    check(&mut world);
    world.spawn((map(4, 0.0, 1), TileQueryCache2d::default()));
    world.spawn(map(-5, 1.0, 3));
    check(&mut world);
    for layer in [9, 4, 0, -5, -12] {
        world.spawn(sprite.with_layer(layer));
        check(&mut world);
    }
}
