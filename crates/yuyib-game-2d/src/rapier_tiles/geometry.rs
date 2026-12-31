//! Прямоугольники не выходят за границы чанка или неполного края карты.

use yuyib_physics::{Aabb2d, RapierDynamicsWorld2d, StaticAabb2d, Vec2};

use super::{SIDE, TileLevel2d, TileRapierError2d};
use crate::{
    TileMap2d,
    cache::{Chunk, rectangles::Layout, validate_map},
};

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

pub(super) fn chunk(
    level: &TileLevel2d,
    index: usize,
    budget: usize,
    indexed: Option<&Chunk>,
) -> Result<(Vec<StaticAabb2d>, usize), TileRapierError2d> {
    let map = &level.map;
    let [width, height] = map.grid;
    let columns = width.div_ceil(SIDE) as usize;
    let x0 = (index % columns) as u32 * SIDE;
    let y0 = (index / columns) as u32 * SIDE;
    let w = (width - x0).min(SIDE) as usize;
    let h = (height - y0).min(SIDE) as usize;
    let (rows, scanned) = if let Some(chunk) = indexed {
        (*chunk.solid_rows(), 0)
    } else {
        let mut rows = [0u32; SIDE as usize];
        for (y, mask) in rows[..h].iter_mut().enumerate() {
            let offset = (y0 as usize + y) * width as usize + x0 as usize;
            let cells = &level.collision.solid()[offset..offset + w];
            for (x, &solid) in cells.iter().enumerate() {
                *mask |= u32::from(solid) << x;
            }
        }
        (rows, w * h)
    };

    let mut rects = Vec::new();
    Layout::CenterHalf.visit(map, [x0, y0], rows, |key, [cx, cy], [hx, hy]| {
        if rects.len() == budget {
            return Err(TileRapierError2d::ColliderLimit);
        }
        let aabb = Aabb2d::new(Vec2::new(hx, hy)).map_err(|_| TileRapierError2d::InvalidBounds)?;
        let rect = StaticAabb2d::new(key, Vec2::new(cx, cy), aabb)
            .map_err(|_| TileRapierError2d::InvalidBounds)?;
        rects
            .try_reserve(1)
            .map_err(|_| TileRapierError2d::Allocation)?;
        rects.push(rect);
        Ok(())
    })?;
    Ok((rects, scanned))
}
