//! Переход между двумя этажами с 1020 общими чанками и правка на месте.

use std::time::{Duration, Instant};
use yuyib_ecs::prelude::{Entity, World};
use yuyib_game_2d::{
    Game2dScene, TileCacheLimits2d, TileLevels2d, TileNavGrid2d, TileNavLimits2d, TileNavSync2d,
    TileQueryCache2d, TileRapier2d, TileRapierSync2d, TileStamp2d,
};
use yuyib_physics::{CollisionGroups2d, DynamicsWorldConfig2d, RapierDynamicsWorld2d, Ray2d, Vec2};
use yuyib_render::{ClearColor, OffscreenRenderer, RenderViewport, wgpu};
use yuyib_render_2d::Lighting2d;

use super::Result;

const WARM: usize = if cfg!(test) { 2 } else { 24 };
const SAMPLES: usize = if cfg!(test) { 4 } else { 120 };
const START: [u32; 2] = [508, 512];
const END: [u32; 2] = [514, 512];
const CELLS: usize = 1024 * 1024;
const EDIT: usize = 1026;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Case {
    Full,
    Indexed,
    UndoRedo,
}

fn prepare(levels: &mut TileLevels2d) -> Result<[TileNavGrid2d; 2]> {
    let open = TileNavGrid2d::from_active(levels, TileNavLimits2d::default())?;
    let mut closed = levels.active().ok_or("missing open floor")?.clone();
    closed.id = "C".into();
    closed.name.clone_from(&closed.id);
    levels.insert(closed)?;
    levels.activate("C")?;
    let mut edit = levels.edit()?;
    let wall = TileStamp2d::filled(0, true);
    // Два чанка за пределами вида и дверь на стыке ещё двух чанков.
    edit.fill_rect([0, 0, 16, 64], wall)?;
    edit.fill_rect([510, 511, 1, 2], wall)?;
    assert_eq!(edit.commit()?.cells().len(), EDIT);
    let closed = TileNavGrid2d::from_active(levels, TileNavLimits2d::default())?;
    Ok([closed, open])
}

fn draw_frame(
    target: &mut OffscreenRenderer,
    scene: &mut Game2dScene,
    world: &mut World,
    view: RenderViewport,
    light: Lighting2d<'_>,
) -> Result<[Instant; 4]> {
    let snapshot = scene.extract_lit_snapshot(world, view, light)?;
    let extracted = Instant::now();
    let mut draw = None;
    target.render_frame(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
        draw = Some((scene.draw_lit_snapshot(frame, &snapshot), Instant::now()));
    });
    let submitted = Instant::now();
    let (result, recorded) = draw.ok_or("missing frame")?;
    let stats = result?;
    target.with_raw_gpu(|device, _| {
        device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(10)),
        })
    })?;
    let done = Instant::now();
    assert_eq!((stats.scene.draw_calls, stats.lighting.draw_calls), (1, 1));
    assert_eq!(
        (stats.scene.visible_tiles, stats.scene.drawn_sprites),
        (43_200, 43_201)
    );
    Ok([extracted, recorded, submitted, done])
}

fn check_update(case: Case, sync: TileNavSync2d, update: TileRapierSync2d) {
    if case == Case::UndoRedo {
        assert_eq!(
            sync,
            TileNavSync2d::Patched {
                examined: EDIT,
                updated: EDIT
            }
        );
        assert_eq!(update.examined_changes, EDIT);
    } else {
        assert_eq!(sync, TileNavSync2d::Unchanged);
    }
    let expected = if case == Case::Full {
        (1024, CELLS)
    } else {
        (4, 0)
    };
    assert_eq!((update.updated_chunks, update.scanned_cells), expected);
}

pub(super) fn compare(
    target: &mut OffscreenRenderer,
    scene: &mut Game2dScene,
    world: &mut World,
    id: Entity,
    light: Lighting2d<'_>,
    frames: &[Vec<u8>],
) -> Result<()> {
    assert!(frames[0] != frames[1]);
    let nav = prepare(&mut world.get_mut::<TileLevels2d>(id).unwrap())?;
    let paths = nav
        .each_ref()
        .map(|n| n.find_path(START, END).expect("reference route"));
    assert_eq!(paths.each_ref().map(|p| p.len() - 1), [30, 6]);
    let door = Ray2d::new(Vec2::new(-14.0, 1.5), Vec2::new(1.0, 0.0))?;
    let fixed = Ray2d::new(Vec2::new(102.0, 1.5), Vec2::new(1.0, 0.0))?;
    let view = RenderViewport::new(0, 0, 1920, 1080)?;
    let mut query = world.query::<(&mut TileLevels2d, &mut TileQueryCache2d)>();
    for case in [Case::Full, Case::Indexed, Case::UndoRedo] {
        let mut grids = nav.clone();
        let mut physics = RapierDynamicsWorld2d::new(DynamicsWorldConfig2d::top_down_60hz())?;
        let mut walls = TileRapier2d::default();
        let mut samples = Vec::with_capacity(SAMPLES);
        let mut common = None;
        {
            let (mut levels, mut cache) = query.get_mut(world, id)?;
            levels.activate("C")?;
            *cache = TileQueryCache2d::retaining(
                TileCacheLimits2d::default(),
                if case == Case::Full { 0 } else { 1024 },
            );
            cache.sync_active(&levels)?;
            walls.sync_indexed(&mut physics, &levels, &cache)?;
        }
        for i in 0..WARM + SAMPLES {
            let open = i % 2 == 0;
            let state = usize::from(open);
            let start = Instant::now();
            let (mut levels, mut cache) = query.get_mut(world, id)?;
            if case == Case::UndoRedo {
                let edit = if open { levels.undo()? } else { levels.redo()? };
                assert_eq!(edit.ok_or("lost floor edit")?.cells().len(), EDIT);
            } else {
                levels.activate(if open { "A" } else { "C" })?;
            }
            if case == Case::Full {
                let level = levels.active().ok_or("missing selected floor")?;
                cache.rebuild(&level.map, Some(&level.collision))?;
            } else {
                cache.sync_active(&levels)?;
            }
            let grid = &mut grids[if case == Case::UndoRedo { 0 } else { state }];
            let sync = grid.sync_active(&levels)?;
            let path = grid.find_path(START, END).ok_or("lost route")?;
            let indexed = Instant::now();
            let update = if case == Case::Full {
                walls.rebuild_active(&mut physics, &levels)?
            } else {
                walls.sync_indexed(&mut physics, &levels, &cache)?
            };
            let ray = physics.raycast(door, 24.0, 8, CollisionGroups2d::all(), None, false)?;
            let synced = Instant::now();
            let [extracted, recorded, submitted, done] =
                draw_frame(target, scene, world, view, light)?;

            assert_eq!(path, paths[state]);
            assert_eq!(ray.map(|(_, distance, _)| distance), (!open).then_some(6.0));
            assert_eq!(physics.collider_count(), if open { 1026 } else { 1028 });
            check_update(case, sync, update);
            if case != Case::Full {
                let hit = physics
                    .raycast(fixed, 0.25, 8, CollisionGroups2d::all(), None, false)?
                    .ok_or("lost common wall")?
                    .0;
                assert_eq!(*common.get_or_insert(hit), hit);
            }
            if !(2..WARM + SAMPLES - 2).contains(&i) {
                assert!(
                    target.capture_rgba8()?.pixels() == frames[state],
                    "{case:?} frame {i}"
                );
            }
            if i >= WARM {
                samples.push([
                    indexed - start,
                    synced - indexed,
                    extracted - synced,
                    recorded - extracted,
                    submitted - recorded,
                    done - submitted,
                    done - start,
                ]);
            }
        }
        let cache = world.get::<TileQueryCache2d>(id).unwrap();
        let builds = match case {
            Case::Full => 1 + WARM + SAMPLES,
            Case::Indexed => 2,
            Case::UndoRedo => 1,
        };
        assert_eq!(cache.stats().rebuilds, u64::try_from(builds)?);
        println!(
            "floors {case:?} warmup={WARM} samples={SAMPLES} rebuilds={builds} routes=30,6 colliders=1028,1026 pixels=exact"
        );
        report(case, &samples);
        walls.release(&mut physics)?;
    }
    world.get_mut::<TileLevels2d>(id).unwrap().activate("A")?;
    Ok(())
}

fn report(case: Case, samples: &[[Duration; 7]]) {
    for (col, metric) in [
        "edit_index_nav",
        "walls_ray",
        "extract",
        "record",
        "submit",
        "wait",
        "total",
    ]
    .into_iter()
    .enumerate()
    {
        let mut times: Vec<_> = samples.iter().map(|row| row[col]).collect();
        times.sort_unstable();
        let ns = |i: usize| times[i].as_nanos();
        let median = ns(SAMPLES / 2 - 1).midpoint(ns(SAMPLES / 2));
        let p95 = ns((SAMPLES * 95).div_ceil(100) - 1);
        println!("{case:?} metric={metric} median_ns={median} p95_ns={p95}");
    }
}
