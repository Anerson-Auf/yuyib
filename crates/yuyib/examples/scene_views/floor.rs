//! Floor coverage shared by the route planner, GPU geometry and picking.
use super::{Result, map::rectangles};
use yuyib::tiled::ImportedTiledMap;

/// No mask means the original full slab. Decorative maps with no unambiguous
/// floor can still be viewed, but a route needs grid-aligned floor data.
pub(super) fn coverage(map: &ImportedTiledMap, routing: bool) -> Result<Option<Vec<bool>>> {
    let mut floors = map
        .visual_layers()
        .iter()
        .filter(|layer| layer.name().eq_ignore_ascii_case("floor"));
    let Some(floor) = floors.next() else {
        return Ok(None);
    };
    if floors.next().is_some() || floor.offset_px() != [0.0; 2] || floor.parallax() != [1.0; 2] {
        return if routing {
            Err("route needs a single grid-aligned floor layer".into())
        } else {
            Ok(None)
        };
    }
    let cells = floor.cells();
    Ok(cells
        .iter()
        .any(Option::is_none)
        .then(|| cells.iter().map(Option::is_some).collect()))
}

pub(super) struct Part {
    pub surface: bool,
    pub center: [f32; 3],
    pub size: [f32; 3],
}

/// Keep grid lines only on shared tile edges, even at rectangle boundaries.
fn runs(
    len: usize,
    mut filled: impl FnMut(usize) -> bool,
    mut emit: impl FnMut(f32, f32) -> Result<()>,
) -> Result<()> {
    let mut first = None;
    for i in 0..=len {
        if i < len && filled(i) {
            first.get_or_insert(i);
        } else if let Some(start) = first.take() {
            emit((start + i) as f32 * 0.5, (i - start) as f32)?;
        }
    }
    Ok(())
}

pub(super) fn geometry(
    grid: [u32; 2],
    cells: Option<Vec<bool>>,
    limit: usize,
) -> Result<Vec<Part>> {
    let [w, d] = grid.map(|n| n as usize);
    let mut parts = Vec::new();
    let mut add = |surface, center, size| -> Result<()> {
        if parts.len() >= limit {
            return Err("the map exceeds the 3D preview budget".into());
        }
        parts.push(Part {
            surface,
            center,
            size,
        });
        Ok(())
    };
    let slabs = match &cells {
        Some(mask) => rectangles(mask.clone(), w),
        None => vec![[0, 0, w, d]],
    };
    // Only the single full slab can extend beyond its footprint.
    let rim = if cells.is_none() { 0.26 } else { 0.0 };
    for slab in slabs {
        let [x, z, sx, sz] = slab.map(|n| n as f32);
        let x = x + sx / 2.0;
        let z = z + sz / 2.0;
        add(false, [x, -0.37, z], [sx + rim, 0.5, sz + rim])?;
        add(true, [x, -0.06, z], [sx, 0.12, sz])?;
    }
    let filled = |x: usize, z: usize| cells.as_ref().is_none_or(|m| m[z * w + x]);
    for x in 1..w {
        runs(
            d,
            |z| filled(x - 1, z) && filled(x, z),
            |z, length| add(false, [x as f32, 0.002, z], [0.027, 0.004, length]),
        )?;
    }
    for z in 1..d {
        runs(
            w,
            |x| filled(x, z - 1) && filled(x, z),
            |x, length| add(false, [x, 0.003, z as f32], [length, 0.004, 0.027]),
        )?;
    }
    Ok(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_small_floor_keeps_only_shared_edges_and_respects_the_budget() -> Result<()> {
        const SIDE: usize = 3;
        let size = [SIDE as u32; 2];
        for bits in 0..1 << (SIDE * SIDE) {
            let mask = (0..SIDE * SIDE)
                .map(|i| bits & (1 << i) != 0)
                .collect::<Vec<_>>();
            let build = |limit| geometry(size, Some(mask.clone()), limit);
            let parts = build(32)?;
            if !parts.is_empty() {
                assert!(build(parts.len() - 1).is_err());
                assert_eq!(build(parts.len())?.len(), parts.len());
            }
            let count = |x: f32, z: f32, height: f32| {
                parts
                    .iter()
                    .filter(|p| {
                        p.center[1] == height
                            && (p.center[0] - x).abs() < p.size[0] * 0.5
                            && (p.center[2] - z).abs() < p.size[2] * 0.5
                    })
                    .count()
            };
            for (i, &filled) in mask.iter().enumerate() {
                let x = (i % SIDE) as f32 + 0.5;
                let z = (i / SIDE) as f32 + 0.5;
                for layer in [-0.06, -0.37] {
                    assert_eq!(count(x, z, layer), usize::from(filled));
                }
                let left = filled && i % SIDE != 0 && mask[i - 1];
                let above = filled && i >= SIDE && mask[i - SIDE];
                assert_eq!(count(x - 0.5, z, 0.002), usize::from(left));
                assert_eq!(count(x, z - 0.5, 0.003), usize::from(above));
            }
        }
        Ok(())
    }
}
