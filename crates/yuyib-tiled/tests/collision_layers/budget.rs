use std::{hint::black_box, time::Instant};

use yuyib_2d::PixelPoint;
use yuyib_tiled::{ImportedTiledTileset2d, ImportedTiledVisualLayer2d};

use super::*;

fn atlas() -> ImportedTiledTileset2d {
    ImportedTiledTileset2d::new(
        "atlas.png",
        [8, 8],
        vec![PixelPoint::default()],
        TextureSize::new(8, 8).unwrap(),
        0,
    )
}

fn layer(name: &str, cells: Vec<Option<u32>>) -> ImportedTiledVisualLayer2d {
    let flips = vec![TileFlip2d::NONE; cells.len()];
    ImportedTiledVisualLayer2d::new(name, cells, flips).unwrap()
}

#[test]
fn layer_budget_includes_the_last_visible_layer_and_rejects_one_more() {
    let assemble = |count: usize| {
        let mut layers = vec![layer("decals", vec![None]); count - 1];
        layers.push(layer("walls", vec![Some(0)]));
        ImportedTiledMap::assemble(
            [1, 1],
            [8, 8],
            vec![atlas()],
            layers,
            vec![false],
            Vec::new(),
        )
        .unwrap()
    };
    let mut exact = assemble(1024);
    let stats = exact.apply_collision_layers("walls", None).unwrap();
    assert_eq!(stats.added_solid_cells, 1);
    let mut extra = assemble(1025);
    assert_eq!(
        extra.apply_collision_layers("walls", None),
        Err(Failure::Limit {
            field: "visual layers",
            actual: 1025,
            limit: 1024
        })
    );
    assert_eq!(extra.solid(), [false]);
}

#[test]
fn million_cells_reuse_the_mask_and_both_visual_layers() {
    const CELLS: usize = 1024 * 1024;
    const PASSES: usize = if cfg!(debug_assertions) { 3 } else { 33 };
    let walls = (0..CELLS).map(|i| (i % 16 == 0).then_some(0)).collect();
    let floor = (0..CELLS).map(|i| (i % 32 >= 2).then_some(0)).collect();
    let solid = (0..CELLS).map(|i| matches!(i % 32, 2 | 16)).collect();
    let mut map = ImportedTiledMap::assemble(
        [1024, 1024],
        [8, 8],
        vec![atlas()],
        vec![layer("walls", walls), layer("floor", floor)],
        solid,
        Vec::new(),
    )
    .unwrap();
    let buffers = |map: &ImportedTiledMap| {
        let [walls, floor] = map.visual_layers() else {
            unreachable!()
        };
        (
            map.solid().as_ptr(),
            walls.cells().as_ptr(),
            walls.flips().as_ptr(),
            floor.cells().as_ptr(),
            floor.flips().as_ptr(),
        )
    };
    let before = buffers(&map);
    let mut samples = [0; PASSES];
    for (i, sample) in samples.iter_mut().enumerate() {
        let start = Instant::now();
        let stats = black_box(&mut map)
            .apply_collision_layers("walls", Some("floor"))
            .unwrap();
        *sample = start.elapsed().as_micros();
        assert_eq!(stats.wall_cells, CELLS / 16);
        assert_eq!(stats.missing_floor_cells, CELLS / 16);
        assert_eq!(stats.solid_cells, CELLS / 8);
        assert_eq!(stats.added_solid_cells, if i == 0 { CELLS / 16 } else { 0 });
        assert_eq!(before, buffers(&map));
    }
    assert!(
        map.solid()
            .iter()
            .enumerate()
            .all(|(i, &value)| value == matches!(i % 32, 0..=2 | 16))
    );
    let first = samples[0];
    samples.sort_unstable();
    eprintln!(
        "cells={CELLS} passes={PASSES} first_us={first} median_us={} max_us={}",
        samples[PASSES / 2],
        samples[PASSES - 1]
    );
}
