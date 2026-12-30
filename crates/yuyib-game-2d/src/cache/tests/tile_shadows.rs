use yuyib_render::RenderViewport;
use yuyib_render_2d::{
    Camera2d, Lighting2d, LightingBudget2d, LightingError2d, PointLight2d, ShadowRect2d,
    SpriteClipRect2d,
};

use super::*;
use crate::{LitSceneError2d, TileShadowLimits2d, TileShadowStats2d};

const LIGHTS: [PointLight2d; 2] = [
    PointLight2d::new([-10.0, -8.0], 50.0, [1.0; 3]),
    PointLight2d::new([-12.0, 8.0], 50.0, [0.5; 3]),
];

fn view() -> RenderViewport {
    RenderViewport::new(0, 0, 64, 64).unwrap()
}

fn setup() -> (World, Entity) {
    let mut levels = selected([128, 64]);
    levels.insert(level("b", [128, 64])).unwrap();
    let mut edit = levels.edit().unwrap();
    edit.fill_rect([63, 29, 1, 6], HIDDEN).unwrap();
    edit.commit().unwrap();
    let mut world = World::new();
    let entity = world.spawn((levels, TileQueryCache2d::default())).id();
    (world, entity)
}

#[test]
fn shared_walls_are_patched_once_and_snapshots_survive_floor_changes() {
    let (mut world, id) = setup();
    let scene = Game2dScene::default();
    let light = Lighting2d::new([0.1; 3], &LIGHTS, &[]);
    let extract = |world: &mut World| scene.extract_lit_snapshot(world, view(), light).unwrap();
    let first = extract(&mut world);
    assert_eq!(
        first.shadows(),
        TileShadowStats2d {
            chunk_queries: 8,
            visited_chunks: 4,
            rebuilt_chunks: 2,
            rectangle_tests: 4,
            occluders: 2,
        }
    );
    assert_eq!(first.lighting_stats().shadow_pairs, 4);
    assert_eq!(first.scene().draws().len(), 0);
    assert_eq!(extract(&mut world).shadows().rebuilt_chunks, 0);

    let paint_cell = |world: &mut World, cell, stamp| {
        paint(&mut world.get_mut::<TileLevels2d>(id).unwrap(), cell, stamp)
    };
    let visual = paint_cell(&mut world, [63, 30], WALL);
    let next = extract(&mut world);
    assert_eq!(next.shadows().rebuilt_chunks, 0);
    assert_eq!(next.scene().draws().len(), 1);
    let open = paint_cell(&mut world, [63, 30], FLOOR);
    let mut index = world.get_mut::<TileQueryCache2d>(id).unwrap();
    index.apply_changes(&open).unwrap();
    index.apply_changes(&open).unwrap();
    assert_eq!(
        index.apply_changes(&visual),
        Err(TileCacheError2d::StaleChanges)
    );
    let door = extract(&mut world);
    assert_eq!(
        (door.shadows().rebuilt_chunks, door.shadows().occluders),
        (1, 3)
    );
    assert_eq!(door.lighting_stats().shadow_pairs, 6);
    world
        .get_mut::<TileLevels2d>(id)
        .unwrap()
        .undo()
        .unwrap()
        .unwrap();
    assert_eq!(extract(&mut world).shadows().rebuilt_chunks, 1);
    world
        .get_mut::<TileLevels2d>(id)
        .unwrap()
        .redo()
        .unwrap()
        .unwrap();
    assert_eq!(extract(&mut world).shadows().occluders, 3);
    assert_eq!(
        (stats(&world, id).patched_cells, stats(&world, id).rebuilds),
        (4, 1)
    );

    paint_cell(&mut world, [63, 30], WALL);
    paint_cell(&mut world, [63, 31], FLOOR);
    assert_eq!(extract(&mut world).shadows().occluders, 2);
    assert_eq!(stats(&world, id).rebuilds, 2);
    world
        .get_mut::<TileLevels2d>(id)
        .unwrap()
        .activate("b")
        .unwrap();
    assert_eq!(extract(&mut world).shadows().occluders, 0);
    world
        .get_mut::<TileLevels2d>(id)
        .unwrap()
        .activate("a")
        .unwrap();
    assert_eq!(extract(&mut world).shadows().occluders, 2);
    assert_eq!(first.scene().draws().len(), 0);
    assert_eq!(door.lighting_stats().shadow_pairs, 6);
}

#[test]
fn returning_to_a_cached_floor_never_reuses_another_floors_shadow_rectangles() {
    let (mut world, entity) = setup();
    *world.get_mut::<TileQueryCache2d>(entity).unwrap() =
        TileQueryCache2d::retaining(TileCacheLimits2d::default(), 8);
    let scene = Game2dScene::default();
    let light = Lighting2d::new([0.1; 3], &LIGHTS, &[]);
    let extract = |world: &mut World| scene.extract_lit_snapshot(world, view(), light).unwrap();
    let first = extract(&mut world);
    {
        let mut levels = world.get_mut::<TileLevels2d>(entity).unwrap();
        levels.activate("b").unwrap();
        paint(&mut levels, [63, 31], HIDDEN);
    }
    assert_eq!(extract(&mut world).shadows().occluders, 1);
    world
        .get_mut::<TileLevels2d>(entity)
        .unwrap()
        .activate("a")
        .unwrap();
    assert_eq!(extract(&mut world).shadows(), first.shadows());
    assert_eq!(extract(&mut world).shadows().rebuilt_chunks, 0);
    assert_eq!(stats(&world, entity).rebuilds, 2);
}

#[test]
fn missing_index_only_matters_for_visible_maps_reached_by_lights() {
    let (mut world, id) = setup();
    world.entity_mut(id).remove::<TileQueryCache2d>();
    let light = Lighting2d::new([0.1; 3], &LIGHTS, &[]);
    let mut scene = Game2dScene::default();
    assert!(
        matches!(scene.extract_lit_snapshot(&mut world, view(), light),
        Err(LitSceneError2d::MissingCache(e)) if e == id)
    );
    let walls = [ShadowRect2d::new([-20.0, -20.0], [20.0, 40.0])];
    let dark = [
        PointLight2d::new([0.0; 2], 10.0, [0.0; 3]),
        PointLight2d::new([60.0; 2], 32.0, [1.0; 3]),
    ];
    for input in [
        Lighting2d {
            ambient: [1.0; 3],
            ..light
        },
        Lighting2d {
            clip: Some(SpriteClipRect2d::new(64, 0, 1, 1)),
            ..light
        },
        Lighting2d {
            occluders: &walls,
            ..light
        },
        Lighting2d {
            lights: &dark,
            ..light
        },
    ] {
        let snapshot = scene
            .extract_lit_snapshot(&mut world, view(), input)
            .unwrap();
        assert_eq!(snapshot.shadows(), TileShadowStats2d::default());
    }
    world.entity_mut(id).insert(ViewMask::from_bits(2));
    scene.set_view_mask(ViewMask::BASE);
    assert_eq!(
        scene
            .extract_lit_snapshot(&mut world, view(), light)
            .unwrap()
            .shadows()
            .occluders,
        0
    );
    scene.set_view_mask(ViewMask::ALL);
    world
        .get_mut::<TileLevels2d>(id)
        .unwrap()
        .set_visible("a", false)
        .unwrap();
    assert_eq!(
        scene
            .extract_lit_snapshot(&mut world, view(), light)
            .unwrap()
            .shadows()
            .occluders,
        0
    );
}

#[test]
fn limits_do_not_truncate_explicit_or_cached_walls() {
    let (mut world, id) = setup();
    let mut scene = Game2dScene::default();
    let explicit = [ShadowRect2d::new([12.0; 2], [1.0; 2])];
    let light = Lighting2d::new([0.1; 3], &LIGHTS, &explicit);
    for (resource, required, limit) in [
        ("tile chunk queries", 8, 7),
        ("tile rectangle tests", 4, 3),
        ("occluders", 3, 2),
        ("shadow pairs", 6, 5),
        ("pixel tests", 4096, 4095),
    ] {
        let mut input = light;
        let mut limits = TileShadowLimits2d::default();
        match resource {
            "tile chunk queries" => limits.max_chunk_queries = limit,
            "tile rectangle tests" => limits.max_rectangle_tests = limit,
            "occluders" => input.budget.max_occluders = limit,
            "shadow pairs" => input.budget.max_shadow_pairs = limit,
            _ => input.budget.max_pixel_tests = limit as u64,
        }
        scene.set_tile_shadow_limits(limits);
        let result = scene.extract_lit_snapshot(&mut world, view(), input);
        assert!(
            matches!(result, Err(LitSceneError2d::Lighting(
            LightingError2d::BudgetExceeded { resource: key, required: n, limit: max }
        )) if (key, n, max) == (resource, required, limit as u64)),
            "{resource}"
        );
    }
    let snapshot = scene
        .extract_lit_snapshot(&mut world, view(), light)
        .unwrap();
    assert_eq!(snapshot.lighting_stats().shadow_pairs, 6);
    world
        .entity_mut(id)
        .insert(TileQueryCache2d::new(TileCacheLimits2d {
            max_query_chunks: 3,
            ..Default::default()
        }));
    assert!(
        matches!(scene.extract_lit_snapshot(&mut world, view(), light),
        Err(LitSceneError2d::Cache { entity, error: TileCacheError2d::QueryLimit { required: 4, maximum: 3 } }) if entity == id)
    );
    assert_eq!(stats(&world, id).indexed_cells, 0);
}

#[test]
fn moved_map_closed_edge_and_bit_127_use_world_collision_coordinates() {
    let mut world = World::new();
    let (map, collision) = TileMapComposer2d::new([65, 65], [2.0, 3.0], atlas())
        .unwrap()
        .stamp([31, 31, 1, 1], |_, _| Some(HIDDEN))
        .unwrap()
        .build()
        .unwrap();
    let id = world
        .spawn((
            map.with_position([-64.0, -96.0])
                .with_parallax_factor([0.0; 2])
                .unwrap(),
            collision,
            TileQueryCache2d::default(),
        ))
        .id();
    let scene = Game2dScene::default();
    let mut lights = [PointLight2d::new([16.0, 16.0], 1.0, [1.0; 3]); 128];
    lights[127] = PointLight2d::new([0.0, 0.0], 2.0, [1.0; 3]);
    let mut input = Lighting2d::new([0.2; 3], &lights, &[]);
    input.budget = LightingBudget2d::MAX;
    let extract = |world: &mut World| scene.extract_lit_snapshot(world, view(), input).unwrap();
    let first = extract(&mut world);
    assert_eq!(first.shadows().occluders, 1);
    assert_eq!(first.lighting_stats().visible_lights, 127);
    world.get_mut::<TileMap2d>(id).unwrap().position[0] -= 1.0;
    let moved = extract(&mut world);
    assert_eq!(moved.shadows().rebuilt_chunks, 1);
    assert_eq!(moved.lighting_stats().visible_lights, 128);
    assert_eq!(moved.lighting_stats().shadow_pairs, 1);
    assert_eq!(stats(&world, id).rebuilds, 1);
}

#[test]
fn diagonal_path_excludes_walls_to_the_side_of_a_narrow_clip() {
    let (map, collision) = TileMapComposer2d::new([96; 2], [1.0; 2], atlas())
        .unwrap()
        .stamp([0, 0, 96, 96], |x, y| {
            matches!((x, y), (4, 69) | (61, 35) | (36, 36)).then_some(HIDDEN)
        })
        .unwrap()
        .build()
        .unwrap();
    let mut world = World::new();
    world.spawn((map, collision, TileQueryCache2d::default()));
    let mut scene = Game2dScene::default();
    *scene.camera_mut() = Camera2d::new([64.0; 2], 1.0);
    let lights = [PointLight2d::new([0.0; 2], 200.0, [1.0; 3])];
    let mut input = Lighting2d::new([0.0; 3], &lights, &[]);
    input.clip = Some(SpriteClipRect2d::new(24, 24, 16, 16));
    input.budget.max_occluders = 1;
    let snapshot = scene
        .extract_lit_snapshot(&mut world, view(), input)
        .unwrap();
    let stats = snapshot.shadows();
    assert_eq!((stats.chunk_queries, stats.visited_chunks), (9, 7));
    assert_eq!((stats.rebuilt_chunks, stats.occluders), (1, 1));
    assert_eq!(snapshot.lighting_stats().shadow_pairs, 1);
}

// Независимая проверка луча по отдельным клеткам, без чанков, масок и проекции GPU.
fn blocked(walls: &[ShadowRect2d], from: [f32; 2], to: [f32; 2]) -> bool {
    walls.iter().any(|wall| {
        let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
        for i in 0..2 {
            let start = f64::from(from[i]);
            let delta = f64::from(to[i]) - start;
            let a = f64::from(wall.origin[i]) - start;
            let b = f64::from(wall.origin[i] + wall.size[i]) - start;
            if delta == 0.0 {
                if a > 0.0 || b < 0.0 {
                    return false;
                }
            } else {
                lo = lo.max((a / delta).min(b / delta));
                hi = hi.min((a / delta).max(b / delta));
            }
        }
        lo <= hi
    })
}

#[test]
fn fractional_cells_and_partial_chunks_match_full_rays_from_every_side() {
    let mut seed = 1987u32;
    let size = [0.3, 0.7];
    let (map, collision) = TileMapComposer2d::new([67, 37], size, atlas())
        .unwrap()
        .stamp([0, 0, 67, 37], |x, y| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed.is_multiple_of(47) || (y == 32 && x > 59) || (x == 31 && y < 9)).then_some(HIDDEN)
        })
        .unwrap()
        .build()
        .unwrap();
    let mut world = World::new();
    let id = world
        .spawn((map.with_position([-9.7, -13.1]), collision))
        .id();
    let full: Vec<_> = extract_tile_collisions_2d(&mut world, TileCollisionLimits::default())
        .unwrap()
        .into_iter()
        .map(|r| ShadowRect2d::new(r.origin, r.size))
        .collect();
    world.entity_mut(id).insert(TileQueryCache2d::default());
    let viewport = RenderViewport::new(17, 26, 48, 40).unwrap();
    let mut covered = [0; 2];
    for position in [
        [-15.0, -4.0],
        [15.0, 1.5],
        [2.0, 15.0],
        [-4.0, -18.0],
        [14.0, -17.0],
        [0.0; 2],
    ] {
        for center in [[0.0; 2], [8.0, 10.0], [-7.0, -10.0]] {
            let camera = Camera2d::new(center, 4.0);
            let lights = [PointLight2d::new(position, 32.0, [1.0; 3])];
            let mut input = Lighting2d::new([0.0; 3], &lights, &[]);
            input.clip = Some(SpriteClipRect2d::new(22, 33, 37, 29));
            let queries = input.shadow_queries(camera, viewport).unwrap();
            let mut walls = Vec::new();
            shadows::collect(
                &mut world,
                ViewMask::ALL,
                &queries,
                &mut walls,
                input.budget,
                TileShadowLimits2d::default(),
            )
            .unwrap();
            for y in 7..36 {
                for x in 5..42 {
                    let p = camera
                        .screen_to_world([x as f32 + 0.5, y as f32 + 0.5], [48, 40])
                        .unwrap();
                    if (p[0] - position[0]).hypot(p[1] - position[1]) >= lights[0].radius {
                        continue;
                    }
                    let expected = blocked(&full, position, p);
                    covered[usize::from(expected)] += 1;
                    assert_eq!(
                        blocked(&walls, position, p),
                        expected,
                        "{position:?} -> {p:?}"
                    );
                }
            }
        }
    }
    assert!(covered[0] > 1000 && covered[1] > 1000);
    assert_eq!(stats(&world, id).rebuilds, 1);
}

#[test]
fn repeated_camera_sweeps_evict_geometry_without_losing_walls() {
    // 129 чанков по 512 изолированных клеток не помещаются одновременно.
    const WIDTH: u32 = 129 * SIDE;
    let (map, collision) = TileMapComposer2d::new([WIDTH, SIDE], [1.0; 2], atlas())
        .unwrap()
        .stamp([0, 0, WIDTH, SIDE], |x, y| {
            (x + y).is_multiple_of(2).then_some(HIDDEN)
        })
        .unwrap()
        .build()
        .unwrap();
    let mut world = World::new();
    let id = world
        .spawn((map, collision, TileQueryCache2d::default()))
        .id();
    let mut scene = Game2dScene::default();
    let mut at = |chunk: u32| {
        let start = (chunk * SIDE) as f32;
        *scene.camera_mut() = Camera2d::new([start + 16.0, 16.0], 2.0);
        let lights = [PointLight2d::new([start + 15.5, 14.5], 12.0, [1.0; 3])];
        let input = Lighting2d::new([0.125; 3], &lights, &[]);
        let snapshot = scene
            .extract_lit_snapshot(&mut world, view(), input)
            .unwrap();
        assert_eq!(snapshot.shadows().rectangle_tests, 512);
        assert!(snapshot.lighting_stats().shadow_pairs > 200);
        (snapshot.shadows().rebuilt_chunks, snapshot.lighting_stats())
    };
    let (built, reference) = at(0);
    assert_eq!(built, 1);
    for chunk in 1..129 {
        assert_eq!(at(chunk), (1, reference));
    }
    assert_eq!(at(128), (0, reference));
    assert_eq!(at(0), (1, reference));
    assert_eq!(at(1), (1, reference));
    assert_eq!(at(0), (0, reference));
    assert_eq!(at(1), (0, reference));
    assert_eq!(stats(&world, id).rebuilds, 1);
}

#[test]
fn restored_collision_mask_replaces_only_changed_shadow_chunks() {
    let mut levels = TileLevels2d::with_saves(11, Default::default(), Default::default());
    levels.insert(level("a", [128, 64])).unwrap();
    levels.activate("a").unwrap();
    let mut edit = levels.edit().unwrap();
    edit.fill_rect([63, 29, 1, 6], HIDDEN).unwrap();
    edit.commit().unwrap();
    let bytes = levels.save_edits().unwrap();
    paint(&mut levels, [63, 30], FLOOR);
    let mut world = World::new();
    let id = world.spawn((levels, TileQueryCache2d::default())).id();
    let scene = Game2dScene::default();
    let light = Lighting2d::new([0.2; 3], &LIGHTS, &[]);
    let extract = |world: &mut World| scene.extract_lit_snapshot(world, view(), light).unwrap();
    let open = extract(&mut world);
    let mut levels = world.get_mut::<TileLevels2d>(id).unwrap();
    assert!(levels.restore_edits(&bytes[..bytes.len() - 1]).is_err());
    assert_eq!(extract(&mut world).shadows().rebuilt_chunks, 0);
    world
        .get_mut::<TileLevels2d>(id)
        .unwrap()
        .restore_edits(&bytes)
        .unwrap();
    let closed = extract(&mut world);
    assert_eq!(
        (open.shadows().occluders, closed.shadows().occluders),
        (3, 2)
    );
    assert_eq!(closed.shadows().rebuilt_chunks, 1);
    assert_eq!(
        (stats(&world, id).rebuilds, stats(&world, id).patched_cells),
        (1, 1)
    );
}

#[test]
fn lights_on_opposite_sides_pay_only_for_walls_between_them_and_the_view() {
    let mut levels = selected([128, 64]);
    let mut edit = levels.edit().unwrap();
    edit.fill_rect([44, 32, 1, 1], HIDDEN).unwrap();
    edit.fill_rect([83, 32, 1, 1], HIDDEN).unwrap();
    edit.commit().unwrap();
    let mut world = World::new();
    world.spawn((levels, TileQueryCache2d::default()));
    let lights = [
        PointLight2d::new([-60.0, 1.0], 160.0, [1.0; 3]),
        PointLight2d::new([60.0, 1.0], 160.0, [1.0; 3]),
    ];
    let mut input = Lighting2d::new([0.0; 3], &lights, &[]);
    input.budget.max_shadow_pairs = 2;
    let snapshot = Game2dScene::default()
        .extract_lit_snapshot(&mut world, view(), input)
        .unwrap();
    assert_eq!(snapshot.shadows().occluders, 2);
    assert_eq!(snapshot.lighting_stats().shadow_pairs, 2);
}
