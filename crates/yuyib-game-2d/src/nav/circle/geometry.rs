//! Расстояние от отрезка между центрами до замкнутого квадрата клетки.

use super::{Cell, Query, TileNavUpdateError2d};

#[cfg(test)]
mod tests;

impl Query<'_> {
    fn fits(&self, [x, y]: Cell) -> bool {
        let [w, h] = self.grid.grid;
        x >= self.pad && y >= self.pad && w - 1 - x >= self.pad && h - 1 - y >= self.pad
    }

    // У всех шагов A* начало уже проверено. Для небольших кругов достаточно
    // двух масок 8×8 с новыми клетками шага. Отражение и перестановка осей
    // дают все восемь направлений без хранения данных на каждую клетку карты.
    pub(super) fn steps(
        &mut self,
    ) -> impl FnMut(Cell, Cell, usize) -> Result<bool, TileNavUpdateError2d> + '_ {
        let masks = (self.pad <= 3).then(|| (self.step_mask([3, 4]), self.step_mask([3, 3])));
        let stride =
            isize::try_from(self.grid.grid[0]).expect("row fits the source collision mask");
        move |from, to, index| {
            let Some((axis, diagonal)) = masks else {
                return self.clear(from, to);
            };
            if !self.fits(to) {
                return Ok(false);
            }
            let dx = if to[0] < from[0] { -1 } else { 1 };
            let dy = if to[1] < from[1] { -stride } else { stride };
            let (mut bits, u, v) = if from[0] == to[0] {
                (axis, dy, 1)
            } else if from[1] == to[1] {
                (axis, dx, stride)
            } else {
                (diagonal, dx, dy)
            };
            while bits != 0 {
                let bit = isize::try_from(bits.trailing_zeros()).expect("bit in 8x8 mask");
                let offset = (bit % 8 - 4) * u + (bit / 8 - 4) * v;
                if !self.open(index.strict_add_signed(offset))? {
                    return Ok(false);
                }
                bits &= bits - 1;
            }
            Ok(true)
        }
    }

    fn step_mask(&self, start: Cell) -> u64 {
        let known = Segment::new(start, start, self.radius);
        let step = Segment::new(start, [4, 4], self.radius);
        let mut bits = 0;
        for y in start[1] - self.pad..=4 + self.pad {
            for x in start[0] - self.pad..=4 + self.pad {
                if !known.touches([x, y]) && step.touches([x, y]) {
                    bits |= 1 << (8 * y + x);
                }
            }
        }
        bits
    }

    pub(super) fn clear(&mut self, mut a: Cell, mut b: Cell) -> Result<bool, TileNavUpdateError2d> {
        let pad = self.pad;
        // Самая близкая к границе точка находится на одном из концов.
        if !self.fits(a) || !self.fits(b) {
            return Ok(false);
        }

        // Идём по длинной оси. Каждую клетку узкой полосы читаем не более раза.
        let steep = a[1].abs_diff(b[1]) > a[0].abs_diff(b[0]);
        if steep {
            a.swap(0, 1);
            b.swap(0, 1);
        }
        if a[0] > b[0] {
            std::mem::swap(&mut a, &mut b);
        }
        let line = Segment::new(a, b, self.radius);
        let width = self.grid.grid[0] as usize;
        let low = a[1].min(b[1]) - pad;
        let high = a[1].max(b[1]) + pad;
        // Для касания смещение центра клетки по каждой оси не больше r + 0.5.
        // Модуль наклона не больше 1, округление строки добавляет ещё 0.5.
        let band = self.band;
        let run = u64::from(b[0] - a[0]);
        let rise = u64::from(b[1].abs_diff(a[1]));
        for x in a[0] - pad..=b[0] + pad {
            let delta = if rise == 0 {
                0
            } else {
                let offset = u64::from(x.clamp(a[0], b[0]) - a[0]);
                u32::try_from((offset * rise + run / 2) / run)
                    .expect("interpolation bounded by the row span")
            };
            let row = if a[1] <= b[1] {
                a[1] + delta
            } else {
                a[1] - delta
            };
            let first = low.max(row.saturating_sub(band));
            let last = high.min(row.saturating_add(band));
            for y in first..=last {
                let [col, row] = if steep { [y, x] } else { [x, y] };
                let index = row as usize * width + col as usize;
                if !self.open(index)? && line.touches([x, y]) {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
}

struct Segment {
    start: Cell,
    dx: i128,
    dy: i128,
    length2: i128,
    endpoint_limit: u128,
    line_limit: u128,
}

impl Segment {
    fn new(start: Cell, end: Cell, radius: f32) -> Self {
        let dx = i128::from(end[0]) - i128::from(start[0]);
        let dy = i128::from(end[1]) - i128::from(start[1]);
        let length2 = dx * dx + dy * dy;
        Self {
            start,
            dx,
            dy,
            length2,
            endpoint_limit: squared_limit(radius, 1),
            line_limit: squared_limit(radius, length2.unsigned_abs()),
        }
    }

    fn touches(&self, cell: Cell) -> bool {
        let x = i128::from(cell[0]) - i128::from(self.start[0]);
        let y = i128::from(cell[1]) - i128::from(self.start[1]);
        let (dx, dy) = (self.dx, self.dy);
        // В половинах клетки и вершины, и центры имеют целые координаты.
        let near_end = |x: i128, y: i128| {
            let x = (2 * x.unsigned_abs()).saturating_sub(1);
            let y = (2 * y.unsigned_abs()).saturating_sub(1);
            x * x + y * y <= self.endpoint_limit
        };
        if near_end(x, y) || near_end(x - dx, y - dy) {
            return true;
        }

        // Проекция квадрата на нормаль к прямой. При пересечении с прямой
        // остаётся проверить две оси квадрата (теорема о разделяющей оси).
        let cross = dx * y - dy * x;
        let gap = 2 * cross.abs() - dx.abs() - dy.abs();
        if gap <= 0 {
            return (0..=dx).contains(&x) && (dy.min(0)..=dy.max(0)).contains(&y);
        }
        let gap = gap.unsigned_abs();
        if gap * gap > self.line_limit {
            return false;
        }
        // Ближайшая к прямой вершина должна проецироваться на сам отрезок.
        // В противном случае минимум уже проверен на одном из его концов.
        let vx = 2 * x + cross.signum() * dy.signum();
        let vy = 2 * y - cross.signum() * dx.signum();
        (0..=2 * self.length2).contains(&(vx * dx + vy * dy))
    }
}

// Для обоих расчётов нормальный радиус равен mantissa * 2^(exponent - 150).
// Субнормальный даёт ноль даже при максимальном отрезке сетки u32.
fn radius_parts(radius: f32) -> (u128, u32) {
    let bits = radius.to_bits();
    let exponent = (bits >> 23) & 0xff;
    let mantissa = u128::from((bits & 0x7f_ffff) | 0x80_0000);
    (mantissa, exponent)
}

fn scaled_floor(value: u128, exponent: u32, bias: u32) -> u128 {
    if exponent >= bias {
        value << (exponent - bias)
    } else {
        value.unbounded_shr(bias - exponent)
    }
}

// Для floor(r + 0.5) и floor(2r + 1.5) достаточно целых четвертей клетки.
// Так ближайший f32 ниже 0.5 не округляется до касания.
pub(super) fn cell_bounds(radius: f32) -> (u32, u32) {
    let (mantissa, exponent) = radius_parts(radius);
    if exponent >= 158 {
        // Диаметр от 2^32 не помещается ни в одну сетку u32.
        return (u32::MAX, u32::MAX);
    }
    let quarters = scaled_floor(mantissa, exponent, 148);
    let pad = u32::try_from((quarters + 2) / 4).expect("radius fits u32");
    let band = u32::try_from(quarters.midpoint(3)).expect("diameter fits u32");
    (pad, band)
}

// Целая часть (2r)² * length². До сдвига нужны максимум 48 + 65 бит.
// После проверки границ и длины исходной Vec<bool> и предел, и квадрат
// зазора помещаются в u128.
fn squared_limit(radius: f32, length2: u128) -> u128 {
    let (mantissa, exponent) = radius_parts(radius);
    scaled_floor(mantissa * mantissa * length2, 2 * exponent, 2 * 149)
}
