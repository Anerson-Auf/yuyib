//! Запросы к маскам столкновений. Снимку принадлежат только выбранные стены.

use std::collections::BTreeMap;

use yuyib_ecs::{ViewMask, prelude::World};
use yuyib_render_2d::{LightingBudget2d, LightingError2d, ShadowQuery2d, ShadowRect2d};

use super::{SIDE, TileCacheError2d, TileQueryCache2d, rectangles::Layout, validate_map};
use crate::{LitSceneError2d, TileMap2d, TileSource, TileSourceFilter, tile_source};

/// Ограничения работы индекса на один освещённый снимок по всем картам.
/// Ноль запрещает работу. Значения выше [`Self::MAX`] не увеличивают потолок.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TileShadowLimits2d {
    /// Сумма площадей запросов в чанках с учётом пересечений и пустот.
    pub max_chunk_queries: usize,
    /// Пары прямоугольников и источников до проверки радиуса и клипа.
    pub max_rectangle_tests: usize,
}

impl TileShadowLimits2d {
    /// Предельные размеры таблицы запросов и работы с прямоугольниками.
    pub const MAX: Self = Self {
        max_chunk_queries: 65_536,
        max_rectangle_tests: 1_048_576,
    };
}

impl Default for TileShadowLimits2d {
    fn default() -> Self {
        Self {
            max_chunk_queries: 16_384,
            max_rectangle_tests: 131_072,
        }
    }
}

/// Работа выборки стен для одной камеры. Явные стены сюда не входят.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TileShadowStats2d {
    /// Пары источников и чанков до устранения повторов.
    pub chunk_queries: usize,
    /// Разные чанки, включая пустые.
    pub visited_chunks: usize,
    /// Непустые чанки, прямоугольники которых пришлось собрать заново.
    pub rebuilt_chunks: usize,
    /// Пары прямоугольников и источников, учтённые в бюджете.
    pub rectangle_tests: usize,
    /// Прямоугольники, отобранные хотя бы одним запросом.
    pub occluders: usize,
}

const MAX_CACHED_RECTS: usize = 65_536;
const _: () = assert!(SIDE as usize * SIDE as usize <= MAX_CACHED_RECTS);

#[derive(Debug, Default)]
pub(super) struct ShadowCache {
    position: [f32; 2],
    entries: BTreeMap<usize, Box<[ShadowRect2d]>>,
    count: usize,
    evict_from: usize,
}

impl ShadowCache {
    pub(super) fn invalidate(&mut self, index: usize) {
        if let Some(old) = self.entries.remove(&index) {
            self.count -= old.len();
        }
    }

    fn rectangles(
        &mut self,
        map: &TileMap2d,
        index: usize,
        origin: [u32; 2],
        rows: &[u32; SIDE as usize],
        stats: &mut TileShadowStats2d,
    ) -> Result<&[ShadowRect2d], TileCacheError2d> {
        // Перемещение карты не меняет версию маски, но сдвигает мировые границы.
        if self.position != map.position {
            *self = Self {
                position: map.position,
                ..Self::default()
            };
        }
        if !self.entries.contains_key(&index) {
            let mut walls = Vec::new();
            Layout::OriginSize.visit(map, origin, *rows, |_, at, size| {
                if (0..2).any(|axis| at[axis] + size[axis] <= at[axis]) {
                    return Err(TileCacheError2d::InvalidBounds);
                }
                walls
                    .try_reserve(1)
                    .map_err(|_| TileCacheError2d::Allocation)?;
                walls.push(ShadowRect2d::new(at, size));
                Ok(())
            })?;
            // Обходим ключи по кругу. При удалении только наименьшего ключа
            // две камеры у начала карты по очереди вытесняли бы друг друга.
            while self.count + walls.len() > MAX_CACHED_RECTS
                && let Some((&victim, _)) = self
                    .entries
                    .range(self.evict_from..)
                    .next()
                    .or_else(|| self.entries.first_key_value())
            {
                self.evict_from = victim.saturating_add(1);
                self.invalidate(victim);
            }
            self.count += walls.len();
            self.entries.insert(index, walls.into_boxed_slice());
            stats.rebuilt_chunks += 1;
        }
        Ok(&self.entries[&index])
    }
}

fn range(map: &TileMap2d, query: ShadowQuery2d) -> Option<([u32; 2], [u32; 2])> {
    let (near, far) = query.bounds();
    let mut first = [0; 2];
    let mut last = [0; 2];
    for axis in 0..2 {
        let start = |n| map.edge(axis, map.position[axis], n);
        // Оба края стены замкнуты, включая источник ровно на стыке чанков.
        let lo = map.partition_axis(axis, |n| {
            f64::from(start(n) + map.tile_size[axis]) < near[axis]
        });
        let end = map.partition_axis(axis, |n| f64::from(start(n)) <= far[axis]);
        if lo >= end {
            return None;
        }
        first[axis] = lo / SIDE;
        last[axis] = (end - 1) / SIDE;
    }
    Some((first, last))
}

fn charge(
    resource: &'static str,
    used: &mut usize,
    amount: usize,
    limit: usize,
) -> Result<(), LitSceneError2d> {
    let required = used.saturating_add(amount);
    if required > limit {
        return Err(LitSceneError2d::Lighting(LightingError2d::BudgetExceeded {
            resource,
            required: required as u64,
            limit: limit as u64,
        }));
    }
    *used = required;
    Ok(())
}

fn candidate_chunks(
    map: &TileMap2d,
    entity: yuyib_ecs::prelude::Entity,
    cache: Option<&TileQueryCache2d>,
    queries: &[ShadowQuery2d],
    probes: &mut usize,
    limit: usize,
) -> Result<BTreeMap<usize, u128>, LitSceneError2d> {
    // Один бит на источник в пределах жёсткого лимита LightingBudget2d.
    const { assert!(LightingBudget2d::MAX.max_lights <= u128::BITS as usize) };
    let columns = map.grid[0].div_ceil(SIDE) as usize;
    let far =
        std::array::from_fn(|i| map.edge(i, map.position[i], map.grid[i] - 1) + map.tile_size[i]);
    let mut chunks = BTreeMap::<usize, u128>::new();
    for (i, &query) in queries.iter().enumerate() {
        if !query.intersects_bounds(map.position, far) {
            continue;
        }
        let Some(([x0, y0], [x1, y1])) = range(map, query) else {
            continue;
        };
        let index = cache.ok_or(LitSceneError2d::MissingCache(entity))?;
        let required = (x1 - x0 + 1) as usize * (y1 - y0 + 1) as usize;
        let maximum = index.limits.max_query_chunks;
        if required > maximum {
            return Err(LitSceneError2d::Cache {
                entity,
                error: TileCacheError2d::QueryLimit { required, maximum },
            });
        }
        charge("tile chunk queries", probes, required, limit)?;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let first = [x * SIDE, y * SIDE];
                let edge = |i, n| map.edge(i, map.position[i], n);
                let min = std::array::from_fn(|i| edge(i, first[i]));
                let max = std::array::from_fn(|i| {
                    let last = (first[i] + (SIDE - 1)).min(map.grid[i] - 1);
                    edge(i, last) + map.tile_size[i]
                });
                if query.intersects_bounds(min, max) {
                    *chunks.entry(y as usize * columns + x as usize).or_default() |= 1 << i;
                }
            }
        }
    }
    Ok(chunks)
}

fn reaches(queries: &[ShadowQuery2d], mut lights: u128, wall: ShadowRect2d) -> bool {
    while lights != 0 {
        let i = lights.trailing_zeros() as usize;
        if queries[i].intersects(wall) {
            return true;
        }
        lights &= lights - 1;
    }
    false
}

pub(crate) fn collect(
    world: &mut World,
    mask: ViewMask,
    queries: &[ShadowQuery2d],
    walls: &mut Vec<ShadowRect2d>,
    budget: LightingBudget2d,
    limits: TileShadowLimits2d,
) -> Result<TileShadowStats2d, LitSceneError2d> {
    let mut stats = TileShadowStats2d::default();
    if queries.is_empty() {
        return Ok(stats);
    }
    let mut count = walls.len();
    let max = TileShadowLimits2d::MAX;
    let max_walls = budget
        .max_occluders
        .min(LightingBudget2d::MAX.max_occluders);
    let mut maps = world.query_filtered::<
        (TileSource, Option<&ViewMask>, Option<&mut TileQueryCache2d>),
        TileSourceFilter,
    >();
    for (source, member, cache) in maps.iter_mut(world) {
        if !mask.sees(member) {
            continue;
        }
        let Some(source) = tile_source(source) else {
            continue;
        };
        let map = source.map;
        if !map.visible || source.collision.is_none() {
            continue;
        }
        let entity = source.entity;
        let error = |error| LitSceneError2d::Cache { entity, error };
        validate_map(map, map.position).map_err(error)?;
        let chunks = candidate_chunks(
            map,
            entity,
            cache.as_deref(),
            queries,
            &mut stats.chunk_queries,
            limits.max_chunk_queries.min(max.max_chunk_queries),
        )?;
        if chunks.is_empty() {
            continue;
        }
        let mut cache = cache.ok_or(LitSceneError2d::MissingCache(entity))?;
        let index = &mut *cache;
        let columns = map.grid[0].div_ceil(SIDE) as usize;
        index.sync(&source).map_err(error)?;
        stats.visited_chunks += chunks.len();
        index.stats.visited_chunks = index
            .stats
            .visited_chunks
            .saturating_add(chunks.len() as u64);
        for (key, lights) in chunks {
            let solid = &index.chunks[key].solid;
            if solid.rows == 0 {
                continue;
            }
            let origin = [(key % columns) as u32 * SIDE, (key / columns) as u32 * SIDE];
            let rects = index
                .shadows
                .rectangles(map, key, origin, &solid.columns, &mut stats)
                .map_err(error)?;
            charge(
                "tile rectangle tests",
                &mut stats.rectangle_tests,
                rects.len() * lights.count_ones() as usize,
                limits.max_rectangle_tests.min(max.max_rectangle_tests),
            )?;
            for &wall in rects {
                if reaches(queries, lights, wall) {
                    charge("occluders", &mut count, 1, max_walls)?;
                    walls.push(wall);
                    stats.occluders += 1;
                }
            }
        }
    }
    Ok(stats)
}
