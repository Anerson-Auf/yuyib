//! Один и тот же разбор битовых строк для теней и статических тел.

use super::SIDE;
use crate::TileMap2d;

#[derive(Clone, Copy)]
pub(crate) enum Layout {
    OriginSize,
    #[cfg(feature = "rapier2d")]
    CenterHalf,
}

struct Span {
    at: f32,
    extent: f32,
    len: u32,
}

impl Layout {
    // Соблюдаем порядок операций f32 обеих моделей. Даже у соседних
    // клеток между границами может остаться представимый просвет.
    fn span(self, map: &TileMap2d, axis: usize, first: u32, length: u32) -> Span {
        let size = map.tile_size[axis];
        let (offset, extent) = match self {
            Self::OriginSize => (0.0, size),
            #[cfg(feature = "rapier2d")]
            Self::CenterHalf => (size * 0.5, size * 0.5),
        };
        let at = |i| map.edge(axis, map.position[axis], i) + offset;
        let mut result = Span {
            at: at(first),
            extent,
            len: 1,
        };
        let min = result.at - offset;
        let mut max = result.at + extent;
        for step in 1..length {
            let next = at(first + step);
            if next - offset > max || next - offset >= next + extent || min >= max {
                break;
            }
            max = next + extent;
            let (at, extent, left) = match self {
                Self::OriginSize => (min, max - min, min),
                #[cfg(feature = "rapier2d")]
                Self::CenterHalf => {
                    let center = min.midpoint(max);
                    let half = (max - min) * 0.5;
                    (center, half, center - half)
                }
            };
            if left == min && at + extent == max {
                result = Span {
                    at,
                    extent,
                    len: step + 1,
                };
            }
        }
        result
    }

    pub(crate) fn visit<E>(
        self,
        map: &TileMap2d,
        [x0, y0]: [u32; 2],
        mut rows: [u32; SIDE as usize],
        mut emit: impl FnMut(u64, [f32; 2], [f32; 2]) -> Result<(), E>,
    ) -> Result<(), E> {
        for row in 0..rows.len() {
            while rows[row] != 0 {
                let col = rows[row].trailing_zeros();
                let run = (rows[row] >> col).trailing_ones();
                let x = self.span(map, 0, x0 + col, run);
                let bits = (u32::MAX >> (SIDE - x.len)) << col;
                let down = rows[row..]
                    .iter()
                    .take_while(|&&r| r & bits == bits)
                    .count();
                let y = self.span(map, 1, y0 + row as u32, down as u32);
                for mask in &mut rows[row..row + y.len as usize] {
                    *mask &= !bits;
                }
                let key = u64::from(y0 + row as u32) * u64::from(map.grid[0]) + u64::from(x0 + col);
                emit(key, [x.at, y.at], [x.extent, y.extent])?;
            }
        }
        Ok(())
    }
}
