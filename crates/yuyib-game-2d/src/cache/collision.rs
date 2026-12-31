//! Кандидаты по неподвижной области или всему пути движения.

use yuyib_ecs::prelude::World;
use yuyib_physics::{Aabb2d, KINEMATIC_AABB_CONTACT_SKIN_2D, Vec2};

use super::{Cells, TileCacheError2d, TileQueryCache2d, validate_map, validate_region};
use crate::{
    TileCollisionExtractError, TileCollisionLimits, TileCollisionRect2d, TileMap2d, TileSource,
    TileSourceFilter, TileViewport2d, tile_source,
};

type Rectangles = Result<Vec<TileCollisionRect2d>, TileCollisionExtractError>;

#[derive(Clone, Copy)]
enum Area {
    All,
    Region(TileViewport2d),
    Sweep {
        center: [f32; 2],
        half: [f32; 2],
        delta: [f32; 2],
    },
}

/// Возвращает твёрдые клетки, которые пересекают область по обеим осям.
/// Одного касания ребром недостаточно. Порядок как у
/// [`crate::extract_tile_collisions_2d`]. Видимость, маски камер и параллакс
/// на столкновения не влияют. Без [`TileQueryCache2d`] читается прямоугольник
/// клеток, с ним пропускаются пустые блоки и строки.
///
/// # Errors
///
/// Отклоняет неверные границы и превышение бюджета индекса или числа
/// прямоугольников. Частичный результат при ошибке не возвращается.
pub fn extract_tile_collisions_in_2d(
    world: &mut World,
    region: TileViewport2d,
    limits: TileCollisionLimits,
) -> Result<Vec<TileCollisionRect2d>, TileCollisionExtractError> {
    validate_region(region)?;
    extract(world, Area::Region(region), limits)
}

pub(crate) fn all_collisions(world: &mut World, limits: TileCollisionLimits) -> Rectangles {
    extract(world, Area::All, limits)
}

pub(crate) fn movement_candidates(
    world: &mut World,
    center: Vec2,
    aabb: Aabb2d,
    delta: Vec2,
    limits: TileCollisionLimits,
) -> Rectangles {
    let half = aabb.half_extents();
    extract(
        world,
        Area::Sweep {
            center: [center.x, center.y],
            half: [half.x, half.y],
            delta: [delta.x, delta.y],
        },
        limits,
    )
}

impl Area {
    fn range(self, map: &TileMap2d) -> Option<([u32; 2], [u32; 2])> {
        let mut first = [0; 2];
        let mut last = [0; 2];
        for i in 0..2 {
            let origin = |n| map.edge(i, map.position[i], n);
            let (lo, end) = match self {
                Self::All => (0, map.grid[i]),
                Self::Region(region) => {
                    let start = region.origin[i];
                    let end = start + region.size[i];
                    if end <= start {
                        return None;
                    }
                    // У прямоугольника правый край равен origin + size.
                    // При дробных размерах он может отличаться от origin(n + 1).
                    (
                        map.partition_axis(i, |n| origin(n) + map.tile_size[i] <= start),
                        map.partition_axis(i, |n| origin(n) < end),
                    )
                }
                Self::Sweep {
                    center,
                    half,
                    delta,
                } => {
                    let (p, h, d) = (center[i], half[i], delta[i]);
                    let end = p + d;
                    // Неверное движение отвергнет сам решатель до обхода кандидатов.
                    if !end.is_finite() || !(p - h).is_finite() || !(p + h).is_finite() {
                        return None;
                    }
                    let tile_half = map.tile_size[i] * 0.5;
                    let tile = |n| origin(n) + tile_half;
                    // Те же операции f32, что при построении StaticAabb2d,
                    // проверке начального пересечения и вычислении зазора.
                    // Охватываем также промежуточную позицию после прохода X.
                    let before = map.partition_axis(i, |n| {
                        let c = tile(n);
                        let right = c + tile_half;
                        right < p.min(end) - h
                            && p - c >= h + tile_half
                            && (d >= 0.0 || (p - h - right) - KINEMATIC_AABB_CONTACT_SKIN_2D > -d)
                    });
                    let through = map.partition_axis(i, |n| {
                        let c = tile(n);
                        let left = c - tile_half;
                        left <= p.max(end) + h
                            || c - p < h + tile_half
                            || (d > 0.0 && (left - (p + h)) - KINEMATIC_AABB_CONTACT_SKIN_2D <= d)
                    });
                    (before, through)
                }
            };
            if lo >= end {
                return None;
            }
            first[i] = lo;
            last[i] = end - 1;
        }
        Some((first, last))
    }
}

fn extract(world: &mut World, area: Area, limits: TileCollisionLimits) -> Rectangles {
    let mut rectangles = Vec::new();
    let mut query =
        world.query_filtered::<(TileSource, Option<&mut TileQueryCache2d>), TileSourceFilter>();
    for (source, cache) in query.iter_mut(world) {
        let Some(source) = tile_source(source) else {
            continue;
        };
        let Some(collision) = source.collision else {
            continue;
        };
        let map = source.map;
        // Сохраняем прежний бюджет всей карты для существующих контроллеров.
        let area = match area {
            Area::Sweep { .. } if cache.is_none() => Area::All,
            other => other,
        };
        if cache.is_some() || !matches!(area, Area::All) {
            validate_map(map, map.position)?;
            if collision.solid.len() != map.tiles.len() {
                return Err(TileCacheError2d::CollisionSize.into());
            }
        }
        let Some((first, last)) = area.range(map) else {
            continue;
        };
        let mut emit = |column, row| {
            if rectangles.len() == limits.max_rectangles {
                return Err(TileCollisionExtractError::LimitExceeded {
                    maximum: limits.max_rectangles,
                });
            }
            rectangles.push(TileCollisionRect2d {
                entity: source.entity,
                column,
                row,
                origin: [
                    map.edge(0, map.position[0], column),
                    map.edge(1, map.position[1], row),
                ],
                size: map.tile_size,
            });
            Ok(())
        };
        if let Some(mut cache) = cache {
            cache.visit(&source, Cells::Solid, (first, last), emit)?;
        } else {
            for row in first[1]..=last[1] {
                for column in first[0]..=last[0] {
                    let index = row as usize * map.grid[0] as usize + column as usize;
                    if collision.is_solid(index) {
                        emit(column, row)?;
                    }
                }
            }
        }
    }
    rectangles.sort_by_key(|rect| (rect.entity.to_bits(), rect.row, rect.column));
    Ok(rectangles)
}
