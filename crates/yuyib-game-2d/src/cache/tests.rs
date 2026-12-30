use std::time::Duration;

use yuyib_2d::{PixelPoint, Texture, TextureRegion, TextureSize};
use yuyib_assets::Assets;
use yuyib_ecs::prelude::{Entity, ViewMask, World};
use yuyib_physics::{Aabb2d, KinematicAabbMoveError, Vec2};

use super::*;
use crate::TileLevels2d;
use crate::{
    Game2dScene, Game2dSceneConfig, KinematicSpriteController2d, Sprite2d, SpriteMoveInput2d,
    TileAnimFrame2d, TileChunkConfig2d, TileChunkExtractError, TileCollisionExtractError,
    TileCollisionLimits, TileFlip2d, TileKinematicAabbError2d, TileKinematicAabbLimits2d,
    TileLevel2d, TileRegionAnimation2d, TileStamp2d, TileViewport2d, extract_tile_collisions_2d,
    extract_tiles_2d, extract_tiles_chunked_2d, resolve_kinematic_tilemap_aabb_2d,
    step_kinematic_sprite_controller_2d, step_tile_map_animations_2d,
};

mod order;
mod retained;
mod tile_shadows;

const FLOOR: TileStamp2d = TileStamp2d::filled(0, false);
const WALL: TileStamp2d = TileStamp2d::filled(1, true);
const HIDDEN: TileStamp2d = TileStamp2d {
    tile: None,
    solid: true,
};

fn atlas() -> Vec<TextureRegion> {
    let mut assets = Assets::new();
    let size = TextureSize::new(16, 8).unwrap();
    let handle = assets.insert(Texture::new(size));
    [0, 8]
        .map(|x| {
            TextureRegion::new(
                handle,
                size,
                PixelPoint { x, y: 0 },
                TextureSize::new(8, 8).unwrap(),
            )
            .unwrap()
        })
        .to_vec()
}

fn level(id: &str, grid: [u32; 2]) -> TileLevel2d {
    let (map, collision) = TileMapComposer2d::new(grid, [2.0, 3.0], atlas())
        .unwrap()
        .build()
        .unwrap();
    TileLevel2d {
        id: id.into(),
        name: id.into(),
        map: map.with_position([-128.0, -96.0]),
        collision,
    }
}

fn selected(grid: [u32; 2]) -> TileLevels2d {
    let mut levels = TileLevels2d::default();
    levels.insert(level("a", grid)).unwrap();
    levels.activate("a").unwrap();
    levels
}

fn paint(levels: &mut TileLevels2d, cell: [u32; 2], value: TileStamp2d) -> TileChanges2d {
    let mut edit = levels.edit().unwrap();
    edit.paint(cell, value).unwrap();
    edit.commit().unwrap()
}

fn stats(world: &World, id: Entity) -> TileCacheStats2d {
    world.get::<TileQueryCache2d>(id).unwrap().stats()
}

fn check_level(world: &mut World, visible: usize, solid: &[[u32; 2]]) {
    let view = TileViewport2d::new([-200.0; 2], [600.0; 2]).unwrap();
    let tiles = extract_tiles_chunked_2d(world, view, TileChunkConfig2d::default()).unwrap();
    assert_eq!(tiles.len(), visible);
    assert_eq!(tiles.draws(), extract_tiles_2d(world, view).draws());
    let rectangles =
        extract_tile_collisions_in_2d(world, view, TileCollisionLimits::default()).unwrap();
    assert_eq!(
        rectangles
            .iter()
            .map(|r| [r.column, r.row])
            .collect::<Vec<_>>(),
        solid
    );
    assert_eq!(
        rectangles,
        extract_tile_collisions_2d(world, TileCollisionLimits::default()).unwrap()
    );
}

#[test]
fn edits_undo_redo_and_level_switches_update_the_ecs_index() {
    let mut levels = selected([65, 33]);
    levels.insert(level("b", [65, 33])).unwrap();
    let mut world = World::new();
    let id = world.spawn((levels, TileQueryCache2d::default())).id();
    check_level(&mut world, 0, &[]);
    let changes = {
        let mut levels = world.get_mut::<TileLevels2d>(id).unwrap();
        let mut edit = levels.edit().unwrap();
        edit.paint_world([-66.0, -3.0], WALL).unwrap();
        edit.paint_world([-64.0, -3.0], FLOOR).unwrap();
        edit.paint_world([-66.0, 0.0], HIDDEN).unwrap();
        edit.paint([64, 32], WALL).unwrap();
        edit.commit().unwrap()
    };
    let expected = [[31, 31], [31, 32], [64, 32]];
    check_level(&mut world, 3, &expected);
    world
        .get_mut::<TileQueryCache2d>(id)
        .unwrap()
        .apply_changes(&changes)
        .unwrap();
    world
        .get_mut::<TileLevels2d>(id)
        .unwrap()
        .undo()
        .unwrap()
        .unwrap();
    check_level(&mut world, 0, &[]);
    {
        let mut levels = world.get_mut::<TileLevels2d>(id).unwrap();
        levels.redo().unwrap().unwrap();
        assert_eq!(paint(&mut levels, [31, 31], WALL).cells().len(), 0);
    }
    check_level(&mut world, 3, &expected);
    assert_eq!(stats(&world, id).patched_cells, 12);
    assert_eq!(stats(&world, id).rebuilds, 1);
    world
        .get_mut::<TileLevels2d>(id)
        .unwrap()
        .activate("b")
        .unwrap();
    check_level(&mut world, 0, &[]);
    assert_eq!(stats(&world, id).rebuilds, 2);
    paint(
        &mut world.get_mut::<TileLevels2d>(id).unwrap(),
        [0, 0],
        HIDDEN,
    );
    check_level(&mut world, 0, &[[0, 0]]);
    world
        .get_mut::<TileLevels2d>(id)
        .unwrap()
        .set_visible("b", false)
        .unwrap();
    check_level(&mut world, 0, &[]);
    world
        .get_mut::<TileLevels2d>(id)
        .unwrap()
        .activate("a")
        .unwrap();
    check_level(&mut world, 3, &expected);
    assert_eq!(stats(&world, id).rebuilds, 3);
    assert_eq!(stats(&world, id).indexed_cells, 3 * 65 * 33);
}

#[test]
fn out_of_order_changes_and_reloaded_ids_cannot_publish_stale_cells() {
    let mut levels = selected([64, 33]);
    let initial = levels.active().unwrap();
    let mut cache = TileQueryCache2d::default();
    cache
        .rebuild(&initial.map, Some(&initial.collision))
        .unwrap();
    let first = paint(&mut levels, [31, 0], FLOOR);
    let second = paint(&mut levels, [32, 1], WALL);
    assert_eq!(
        cache.apply_changes(&second),
        Err(TileCacheError2d::StaleChanges)
    );
    cache.apply_changes(&first).unwrap();
    cache.apply_changes(&second).unwrap();
    assert_eq!(
        cache.apply_changes(&first),
        Err(TileCacheError2d::StaleChanges)
    );
    assert_eq!(cache.stats().patched_cells, 2);

    let mut world = World::new();
    let id = world.spawn((levels, cache)).id();
    check_level(&mut world, 2, &[[32, 1]]);
    assert_eq!(stats(&world, id).rebuilds, 1);
    // Два пропущенных шага. Применение только последнего оставило бы фантомную стену.
    {
        let mut levels = world.get_mut::<TileLevels2d>(id).unwrap();
        levels.undo().unwrap().unwrap();
        paint(&mut levels, [1, 0], HIDDEN);
    }
    check_level(&mut world, 1, &[[1, 0]]);
    assert_eq!(stats(&world, id).rebuilds, 2);
    let mut replacement = selected([64, 33]);
    let delta = paint(&mut replacement, [63, 32], WALL);
    assert_eq!(
        world
            .get_mut::<TileQueryCache2d>(id)
            .unwrap()
            .apply_changes(&delta),
        Err(TileCacheError2d::StaleChanges)
    );
    world.entity_mut(id).insert(replacement);
    check_level(&mut world, 1, &[[63, 32]]);
    assert_eq!(stats(&world, id).rebuilds, 3);
}

#[test]
fn raw_grid_replacements_and_placement_changes_use_live_components() {
    let mut world = World::new();
    let (map, collision) = TileMapComposer2d::new([2, 1], [1.0; 2], atlas())
        .unwrap()
        .stamp([0, 0, 1, 1], |_, _| Some(WALL))
        .unwrap()
        .build()
        .unwrap();
    let id = world
        .spawn((map, collision, TileQueryCache2d::default()))
        .id();
    check_level(&mut world, 1, &[[0, 0]]);
    let local = TileViewport2d::new([-3.0, -2.0], [1.0; 2]).unwrap();
    {
        let mut map = world.get_mut::<TileMap2d>(id).unwrap();
        map.position = local.origin;
        map.visible = false;
    }
    let rects =
        extract_tile_collisions_in_2d(&mut world, local, TileCollisionLimits::default()).unwrap();
    assert_eq!(rects.len(), 1);
    assert_eq!(stats(&world, id).rebuilds, 1);
    check_level(&mut world, 0, &[[0, 0]]);
    world
        .entity_mut(id)
        .insert(TileCollision2d::new([2, 1], vec![false, true]).unwrap());
    check_level(&mut world, 0, &[[1, 0]]);
    world
        .entity_mut(id)
        .insert(TileMap2d::new([2, 1], [1.0; 2], atlas(), vec![Some(1); 2]).unwrap());
    check_level(&mut world, 2, &[[1, 0]]);
    assert_eq!(stats(&world, id).rebuilds, 3);
    world.entity_mut(id).remove::<TileCollision2d>();
    check_level(&mut world, 2, &[]);
    assert_eq!(stats(&world, id).rebuilds, 4);
}

#[test]
fn scene_filters_masks_and_keeps_animated_flipped_tiles_and_parallax() {
    let mut world = World::new();
    let tick = Duration::from_millis(100);
    let anim = TileRegionAnimation2d::new(
        0,
        [0, 1]
            .map(|region_index| TileAnimFrame2d {
                region_index,
                duration: tick,
            })
            .to_vec(),
    )
    .unwrap();
    let map = TileMap2d::new([1, 1], [2.0; 2], atlas(), vec![Some(0)])
        .unwrap()
        .with_flips(vec![TileFlip2d::from_tiled_gid_flags(0x8000_0000)])
        .unwrap()
        .with_region_animations(vec![anim])
        .unwrap()
        .with_parallax_factor([0.0; 2])
        .unwrap()
        .with_layer(2);
    let collision = TileCollision2d::new([1, 1], vec![true]).unwrap();
    let id = world
        .spawn((map, collision, TileQueryCache2d::default()))
        .id();
    let hidden = world
        .spawn((
            TileMap2d::new([1, 1], [1.0; 2], atlas(), vec![Some(0)]).unwrap(),
            TileQueryCache2d::new(TileCacheLimits2d {
                max_cells: 0,
                ..Default::default()
            }),
            ViewMask::NONE,
        ))
        .id();
    let scene = Game2dScene::new(Game2dSceneConfig::default());
    let first = scene.extract_snapshot(&mut world, [32, 32]).unwrap();
    assert_eq!(first.draws().len(), 1);
    assert_eq!(first.draws()[0].region.origin().x, 0);
    assert!(first.draws()[0].size[0] < 0.0);
    step_tile_map_animations_2d(&mut world, tick);
    let second = scene.extract_snapshot(&mut world, [48, 48]).unwrap();
    assert_eq!(second.draws()[0].region.origin().x, 8);
    assert_ne!(first.draws()[0].position, second.draws()[0].position);
    let area = TileViewport2d::new([0.0; 2], [1.0; 2]).unwrap();
    assert_eq!(
        extract_tile_collisions_in_2d(&mut world, area, TileCollisionLimits::default())
            .unwrap()
            .len(),
        1
    );
    assert_eq!(stats(&world, hidden), TileCacheStats2d::default());
    assert_eq!(stats(&world, id).rebuilds, 1);
}

#[test]
fn build_and_query_budgets_are_checked_without_partial_results() {
    let source = level("a", [33, 1]);
    let limits = TileCacheLimits2d {
        max_cells: 33,
        max_chunks: 2,
        max_query_chunks: 1,
    };
    let mut cache = TileQueryCache2d::new(limits);
    cache.rebuild(&source.map, Some(&source.collision)).unwrap();
    let before = cache.stats();
    let too_large = level("b", [34, 1]);
    assert_eq!(
        cache.rebuild(&too_large.map, None),
        Err(TileCacheError2d::CellLimit {
            required: 34,
            maximum: 33
        })
    );
    assert_eq!(
        cache.rebuild(&source.map, Some(&too_large.collision)),
        Err(TileCacheError2d::CollisionSize)
    );
    assert_eq!(cache.stats(), before);
    let mut tight = TileQueryCache2d::new(TileCacheLimits2d {
        max_chunks: 1,
        ..limits
    });
    assert_eq!(
        tight.rebuild(&source.map, None),
        Err(TileCacheError2d::ChunkLimit {
            required: 2,
            maximum: 1
        })
    );

    let mut world = World::new();
    let id = world.spawn((source.map, source.collision, cache)).id();
    let wide = TileViewport2d::new([-128.0, -96.0], [66.0, 3.0]).unwrap();
    let narrow = TileViewport2d::new(wide.origin, [64.0, 3.0]).unwrap();
    assert_eq!(
        extract_tiles_chunked_2d(&mut world, wide, TileChunkConfig2d::default()).unwrap_err(),
        TileChunkExtractError::Cache(TileCacheError2d::QueryLimit {
            required: 2,
            maximum: 1
        })
    );
    assert_eq!(
        extract_tile_collisions_in_2d(&mut world, wide, TileCollisionLimits::default()),
        Err(TileCollisionExtractError::Cache(
            TileCacheError2d::QueryLimit {
                required: 2,
                maximum: 1
            }
        ))
    );
    assert_eq!(stats(&world, id), before);
    assert!(
        extract_tile_collisions_in_2d(&mut world, narrow, TileCollisionLimits::default())
            .unwrap()
            .is_empty()
    );
    assert_eq!(stats(&world, id).visited_chunks, 1);
    world
        .entity_mut(id)
        .insert((too_large.map, too_large.collision));
    assert!(matches!(
        extract_tile_collisions_in_2d(&mut world, narrow, TileCollisionLimits::default()),
        Err(TileCollisionExtractError::Cache(
            TileCacheError2d::CellLimit { .. }
        ))
    ));
    assert_eq!(stats(&world, id).rebuilds, 1);
}

#[test]
fn invalid_regions_and_exact_edges_have_explicit_results() {
    let mut world = World::new();
    for bad in [
        TileViewport2d {
            origin: [f32::NAN, 1.0],
            size: [1.0; 2],
        },
        TileViewport2d {
            origin: [f32::MAX; 2],
            size: [f32::MAX; 2],
        },
        TileViewport2d {
            origin: [0.0; 2],
            size: [0.0; 2],
        },
        TileViewport2d {
            origin: [0.0; 2],
            size: [1.0, -1.0],
        },
    ] {
        assert_eq!(
            extract_tile_collisions_in_2d(&mut world, bad, TileCollisionLimits::default()),
            Err(TileCollisionExtractError::Cache(
                TileCacheError2d::InvalidBounds
            ))
        );
    }
    let mut levels = selected([64, 32]);
    paint(&mut levels, [31, 31], WALL);
    paint(&mut levels, [32, 31], WALL);
    world.spawn((levels, TileQueryCache2d::default()));
    let limited = TileCollisionLimits { max_rectangles: 1 };
    let edge = TileViewport2d::new([-64.0, -3.0], [2.0, 3.0]).unwrap();
    let hits = extract_tile_collisions_in_2d(&mut world, edge, limited).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].column, 32);
    let both = TileViewport2d::new([(-64.0_f32).next_down(), -3.0], edge.size).unwrap();
    assert_eq!(
        extract_tile_collisions_in_2d(&mut world, both, limited),
        Err(TileCollisionExtractError::LimitExceeded { maximum: 1 })
    );
    let config = TileChunkConfig2d::new([3, 5], 1).unwrap();
    assert_eq!(
        extract_tiles_chunked_2d(&mut world, both, config).unwrap_err(),
        TileChunkExtractError::DrawLimitExceeded { maximum: 1 }
    );
    let hits = extract_tile_collisions_in_2d(&mut world, edge, limited).unwrap();
    assert_eq!(hits[0].column, 32);
}

#[test]
fn controller_budgets_the_local_sweep_in_a_million_solid_cells() {
    let (map, mask) = TileMapComposer2d::new([1024, 1024], [4.0, 3.0], atlas())
        .unwrap()
        .fill_solid(true)
        .stamp([509, 512, 3, 1], |_, _| Some(FLOOR))
        .unwrap()
        .build()
        .unwrap();
    let actor_region = map.regions()[0];
    let mut world = World::new();
    let level = world
        .spawn((
            map.with_position([-2048.0, -1536.0]).with_visible(false),
            mask,
            ViewMask::NONE,
            TileQueryCache2d::default(),
        ))
        .id();
    let actor = world
        .spawn((
            Sprite2d::new(actor_region).with_position([-6.0, 1.5]),
            KinematicSpriteController2d::new([1.0; 2], 6.0).unwrap(),
        ))
        .id();
    let right = SpriteMoveInput2d::new([1.0, 0.0]).unwrap();
    let one = TileKinematicAabbLimits2d::new(1).unwrap();
    let step =
        step_kinematic_sprite_controller_2d(&mut world, actor, right, Duration::from_secs(1), one)
            .unwrap();
    assert_eq!(step.movement.final_center, Vec2::new(-1.0, 1.5));
    let hit = step.movement.contacts()[0].tile;
    assert_eq!((hit.entity, hit.column, hit.row), (level, 512, 512));
    let work = stats(&world, level);
    assert_eq!(work.indexed_cells, 1024 * 1024);
    assert_eq!((work.visited_chunks, work.visited_cells), (2, 1));
    let before = *world.get::<Sprite2d>(actor).unwrap();
    assert!(matches!(
        step_kinematic_sprite_controller_2d(&mut world, actor, right, Duration::from_secs(2), one),
        Err(crate::KinematicSpriteControllerError2d::TileCollision(
            TileKinematicAabbError2d::Extraction(TileCollisionExtractError::LimitExceeded {
                maximum: 1
            })
        ))
    ));
    assert_eq!(world.get::<Sprite2d>(actor), Some(&before));
    assert_eq!(stats(&world, level).rebuilds, 1);
}

#[test]
fn contact_gap_spans_several_tiny_cells_in_both_directions() {
    let mut world = World::new();
    let (map, mask) = TileMapComposer2d::new([9, 9], [0.125; 2], atlas())
        .unwrap()
        .stamp([4, 4, 1, 1], |_, _| Some(HIDDEN))
        .unwrap()
        .build()
        .unwrap();
    world.spawn((
        map.with_position([-0.5; 2]),
        mask,
        TileQueryCache2d::default(),
    ));
    let aabb = Aabb2d::new(Vec2::new(0.125, 0.125)).unwrap();
    for (p, d) in [(-0.75, 0.125), (0.875, -0.125)] {
        for (center, delta) in [
            (Vec2::new(p, 0.0), Vec2::new(d, 0.0)),
            (Vec2::new(0.0, p), Vec2::new(0.0, d)),
        ] {
            let movement = resolve_kinematic_tilemap_aabb_2d(
                &mut world,
                center,
                aabb,
                delta,
                Default::default(),
            )
            .unwrap();
            assert_eq!(movement.contacts().len(), 1);
            assert_eq!(movement.applied_delta, delta);
        }
    }
    assert!(matches!(
        resolve_kinematic_tilemap_aabb_2d(
            &mut world,
            Vec2::ZERO,
            aabb,
            Vec2::ZERO,
            Default::default()
        ),
        Err(TileKinematicAabbError2d::Physics(
            KinematicAabbMoveError::InitialOverlap { .. }
        ))
    ));
    assert!(matches!(
        resolve_kinematic_tilemap_aabb_2d(
            &mut world,
            Vec2::ZERO,
            aabb,
            Vec2::new(f32::NAN, 1.0),
            Default::default()
        ),
        Err(TileKinematicAabbError2d::Physics(
            KinematicAabbMoveError::InvalidInput(_)
        ))
    ));
}

#[test]
fn areas_and_diagonal_sweeps_match_a_full_scan_on_overlapping_layers() {
    let mut reference = World::new();
    let mut indexed = World::new();
    for layer in [2, -1, 2] {
        let (map, collision) = TileMapComposer2d::new([67, 45], [0.7, 1.1], atlas())
            .unwrap()
            .stamp([0, 0, 67, 45], |x, y| match (x * 37 + y * 17) % 53 {
                0 => Some(HIDDEN),
                1 => Some(WALL),
                2..=4 => Some(FLOOR),
                _ => None,
            })
            .unwrap()
            .build()
            .unwrap();
        let map = map.with_layer(layer).with_position([-24.5, -37.8]);
        let id = reference.spawn((map.clone(), collision.clone())).id();
        let other = indexed
            .spawn((map, collision, TileQueryCache2d::default()))
            .id();
        assert_eq!(id, other);
    }
    let all = extract_tile_collisions_2d(&mut reference, TileCollisionLimits::default()).unwrap();
    assert_eq!(
        extract_tile_collisions_2d(&mut indexed, TileCollisionLimits::default()).unwrap(),
        all
    );
    let mut state = 17_u32;
    let mut sample = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f32::from((state >> 16) as u16) / 65536.0
    };
    let mut hits = 0;
    for _ in 0..192 {
        let pos = [sample() * 60.0 - 30.0, sample() * 60.0 - 44.0];
        let size = [0.1 + 12.0 * sample(), 0.1 + 15.0 * sample()];
        let view = TileViewport2d::new(pos, size).unwrap();
        let full = extract_tiles_2d(&mut reference, view);
        let draws = extract_tiles_chunked_2d(
            &mut indexed,
            view,
            TileChunkConfig2d::new([7, 13], 1024).unwrap(),
        )
        .unwrap();
        assert_eq!(draws.draws(), full.draws());
        let expected = all
            .iter()
            .copied()
            .filter(|r| {
                (0..2).all(|i| r.origin[i] < pos[i] + size[i] && pos[i] < r.origin[i] + r.size[i])
            })
            .collect::<Vec<_>>();
        for world in [&mut reference, &mut indexed] {
            let actual =
                extract_tile_collisions_in_2d(world, view, TileCollisionLimits::default()).unwrap();
            assert_eq!(actual, expected);
        }
        let center = Vec2::new(pos[0], pos[1]);
        let aabb = Aabb2d::new(Vec2::new(0.02 + sample(), 0.02 + sample())).unwrap();
        let delta = Vec2::new(24.0 * sample() - 12.0, 26.0 * sample() - 13.0);
        let sweep = |world: &mut World| {
            resolve_kinematic_tilemap_aabb_2d(world, center, aabb, delta, Default::default())
        };
        let (full, local) = (sweep(&mut reference), sweep(&mut indexed));
        match (&full, &local) {
            (
                Err(TileKinematicAabbError2d::Physics(KinematicAabbMoveError::InitialOverlap {
                    ..
                })),
                Err(TileKinematicAabbError2d::Physics(KinematicAabbMoveError::InitialOverlap {
                    ..
                })),
            ) => (),
            _ => {
                assert_eq!(local, full, "center {center:?}, delta {delta:?}");
                hits += full.unwrap().contacts().len();
            }
        }
    }
    assert!(hits > 20);
}

#[test]
fn rejected_cold_queries_do_not_allocate_or_swap_the_index() {
    let source = level("a", [1024, 33]);
    let cache = TileQueryCache2d::new(TileCacheLimits2d {
        max_query_chunks: 1,
        ..Default::default()
    });
    let mut world = World::new();
    let id = world.spawn((source.map, source.collision, cache)).id();
    let view = TileViewport2d::new([-128.0, -96.0], [2048.0, 99.0]).unwrap();
    assert_eq!(
        extract_tiles_chunked_2d(&mut world, view, TileChunkConfig2d::default()).unwrap_err(),
        TileChunkExtractError::Cache(TileCacheError2d::QueryLimit {
            required: 64,
            maximum: 1
        })
    );
    assert_eq!(stats(&world, id), TileCacheStats2d::default());
    let small = TileViewport2d::new(view.origin, [1.0; 2]).unwrap();
    extract_tiles_chunked_2d(&mut world, small, TileChunkConfig2d::default()).unwrap();
    assert_eq!(stats(&world, id).rebuilds, 1);
    world.get_mut::<TileMap2d>(id).unwrap().position[1] = f32::INFINITY;
    assert_eq!(
        extract_tile_collisions_in_2d(&mut world, small, TileCollisionLimits::default()),
        Err(TileCollisionExtractError::Cache(
            TileCacheError2d::InvalidBounds
        ))
    );
    world.get_mut::<TileMap2d>(id).unwrap().position[1] = -96.0;
    world
        .entity_mut(id)
        .insert(TileCollision2d::new([1, 1], vec![true]).unwrap());
    assert_eq!(
        extract_tiles_chunked_2d(&mut world, small, TileChunkConfig2d::default()).unwrap_err(),
        TileChunkExtractError::Cache(TileCacheError2d::CollisionSize)
    );
    assert_eq!(stats(&world, id).rebuilds, 1);
}

#[test]
fn mixed_maps_preserve_contact_ties_and_the_uncached_limit() {
    let mut world = World::new();
    let (map, collision) = TileMapComposer2d::new([2, 1], [1.0; 2], atlas())
        .unwrap()
        .fill_solid(true)
        .build()
        .unwrap();
    let a = world.spawn((map.clone(), collision.clone())).id();
    let b = world
        .spawn((map, collision, TileQueryCache2d::default()))
        .id();
    let run = |world: &mut World, limit| {
        resolve_kinematic_tilemap_aabb_2d(
            world,
            Vec2::new(-1.0, 0.5),
            Aabb2d::new(Vec2::new(0.25, 0.25)).unwrap(),
            Vec2::new(0.5, 0.0),
            TileKinematicAabbLimits2d::new(limit).unwrap(),
        )
    };
    assert_eq!(
        run(&mut world, 2),
        Err(TileKinematicAabbError2d::Extraction(
            TileCollisionExtractError::LimitExceeded { maximum: 2 }
        ))
    );
    let movement = run(&mut world, 3).unwrap();
    assert_eq!(
        movement.contacts()[0].tile.entity.to_bits(),
        a.to_bits().min(b.to_bits())
    );
    world.entity_mut(a).insert(TileQueryCache2d::default());
    assert_eq!(run(&mut world, 2).unwrap(), movement);
}

#[test]
fn subpixel_queries_and_invalid_motion_do_not_start_a_rebuild() {
    let (map, mask) = TileMapComposer2d::new([1, 1], [32.0, 8.0], atlas())
        .unwrap()
        .fill(Some(0))
        .fill_solid(true)
        .build()
        .unwrap();
    let mut world = World::new();
    let id = world
        .spawn((
            map.with_position([100_000_000.0, -4.0]),
            mask,
            TileQueryCache2d::default(),
        ))
        .id();
    // При таком начале пиксель уже меньше шага f32, обе границы совпали.
    let tiny = TileViewport2d::new([100_000_008.0, -2.0], [1.0, 2.0]).unwrap();
    let full = extract_tiles_2d(&mut world, tiny);
    assert!(full.is_empty());
    assert_eq!(
        extract_tiles_chunked_2d(&mut world, tiny, TileChunkConfig2d::default()).unwrap(),
        full
    );
    assert!(
        extract_tile_collisions_in_2d(&mut world, tiny, TileCollisionLimits::default())
            .unwrap()
            .is_empty()
    );
    let movement = resolve_kinematic_tilemap_aabb_2d(
        &mut world,
        Vec2::new(100_000_008.0, 0.0),
        Aabb2d::new(Vec2::new(1.0, 1.0)).unwrap(),
        Vec2::new(f32::NAN, 1.0),
        TileKinematicAabbLimits2d::default(),
    );
    assert!(matches!(
        movement,
        Err(TileKinematicAabbError2d::Physics(
            KinematicAabbMoveError::InvalidInput(_)
        ))
    ));
    assert_eq!(stats(&world, id), TileCacheStats2d::default());
}
