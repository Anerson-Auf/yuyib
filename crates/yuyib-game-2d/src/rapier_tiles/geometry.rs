//! Прямоугольники не выходят за границы чанка или неполного края карты.

use yuyib_physics::{Aabb2d, RapierDynamicsWorld2d, StaticAabb2d, Vec2};

use super::{SIDE, TileLevel2d, TileRapierError2d};
use crate::{TileMap2d, cache::validate_map};

pub(super) fn validate_bounds(map: &TileMap2d) -> Result<(), TileRapierError2d> {
    validate_map(map, map.position).map_err(|_| TileRapierError2d::InvalidBounds)?;
    let limit = RapierDynamicsWorld2d::MAX_GEOMETRY_COORDINATE;
    for (axis, start) in map.position.into_iter().enumerate() {
        if start < -limit || map.edge(axis, start, map.grid[axis]) > limit {
            return Err(TileRapierError2d::InvalidBounds);
        }
        // У края диапазона f32 шаг сетки ещё различим, а половина клетки
        // может округлить обе границы в её центр. Не скрывать это объединением.
        let half = map.tile_size[axis] * 0.5;
        for i in 0..map.grid[axis] {
            let center = map.edge(axis, start, i) + half;
            if center - half >= center + half || center - half < -limit || center + half > limit {
                return Err(TileRapierError2d::InvalidBounds);
            }
        }
    }
    Ok(())
}

struct Span {
    center: f32,
    half: f32,
    len: u32,
}

// Повторяем вычисление центра из build_tile_static_colliders_2d. Объединяем
// только непрерывные интервалы, обе внешние границы которых сохраняются в f32.
fn span(map: &TileMap2d, axis: usize, first: u32, length: u32) -> Span {
    let half = map.tile_size[axis] * 0.5;
    let center = |i| map.edge(axis, map.position[axis], i) + half;
    let start = center(first);
    let mut result = Span {
        center: start,
        half,
        len: 1,
    };
    let min = start - half;
    let mut max = start + half;
    for step in 1..length {
        let next = center(first + step);
        if next - half > max {
            break;
        }
        max = next + half;
        let c = min.midpoint(max);
        let h = (max - min) * 0.5;
        if c - h == min && c + h == max {
            result = Span {
                center: c,
                half: h,
                len: step + 1,
            };
        }
    }
    result
}

pub(super) fn chunk(
    level: &TileLevel2d,
    index: usize,
    budget: usize,
) -> Result<(Vec<StaticAabb2d>, usize), TileRapierError2d> {
    let map = &level.map;
    let [width, height] = map.grid;
    let columns = width.div_ceil(SIDE) as usize;
    let x0 = (index % columns) as u32 * SIDE;
    let y0 = (index / columns) as u32 * SIDE;
    let w = (width - x0).min(SIDE) as usize;
    let h = (height - y0).min(SIDE) as usize;
    let mut rows = [0u32; SIDE as usize];
    for (y, mask) in rows[..h].iter_mut().enumerate() {
        let offset = (y0 as usize + y) * width as usize + x0 as usize;
        let cells = &level.collision.solid()[offset..offset + w];
        for (x, &solid) in cells.iter().enumerate() {
            *mask |= u32::from(solid) << x;
        }
    }

    let mut rects = Vec::new();
    for row in 0..h {
        while rows[row] != 0 {
            if rects.len() == budget {
                return Err(TileRapierError2d::ColliderLimit);
            }
            let col = rows[row].trailing_zeros();
            let run = (rows[row] >> col).trailing_ones();
            let x = span(map, 0, x0 + col, run);
            let bits = (u32::MAX >> (SIDE - x.len)) << col;
            let down = rows[row..h]
                .iter()
                .take_while(|&&r| r & bits == bits)
                .count();
            let y = span(map, 1, y0 + row as u32, down as u32);
            for mask in &mut rows[row..row + y.len as usize] {
                *mask &= !bits;
            }
            let key = u64::from(y0 + row as u32) * u64::from(width) + u64::from(x0 + col);
            let aabb = Aabb2d::new(Vec2::new(x.half, y.half))
                .map_err(|_| TileRapierError2d::InvalidBounds)?;
            let rect = StaticAabb2d::new(key, Vec2::new(x.center, y.center), aabb)
                .map_err(|_| TileRapierError2d::InvalidBounds)?;
            rects
                .try_reserve(1)
                .map_err(|_| TileRapierError2d::Allocation)?;
            rects.push(rect);
        }
    }
    Ok((rects, w * h))
}
