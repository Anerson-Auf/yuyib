//! Запросы для круга на том же снимке, что и обычный поиск по клеткам.

use super::{
    TileNavGrid2d, TileNavOutcome2d, TileNavSearch2d, TileNavStats2d, TileNavUpdateError2d,
};

mod geometry;

type Cell = [u32; 2];

impl TileNavGrid2d {
    /// Верхняя граница извлечений из очереди для одного поиска с радиусом.
    pub const MAX_CIRCLE_NODES: usize = 131_072;

    /// Верхняя граница чтений маски и препятствий за один запрос круга.
    pub const MAX_CIRCLE_CHECKS: usize = 16_777_216;

    /// Проверяет весь отрезок между центрами клеток, включая оба конца.
    /// Радиус измеряется в клетках. Касание стены, временного препятствия
    /// или края сетки запрещено, в том числе при нулевом радиусе.
    /// Каждая проверенная клетка списывается из `checks_left`.
    ///
    /// # Errors
    ///
    /// [`TileNavUpdateError2d::InvalidRadius`] при отрицательном или неконечном
    /// радиусе, `OutOfBounds` для неверных координат, `CheckLimit` при нехватке
    /// проверок. Один вызов расходует до [`Self::MAX_CIRCLE_CHECKS`] проверок.
    pub fn is_segment_clear(
        &self,
        start: [u32; 2],
        goal: [u32; 2],
        radius: f32,
        checks_left: &mut usize,
    ) -> Result<bool, TileNavUpdateError2d> {
        let mut query = Query::new(self, radius, checks_left)?;
        self.endpoints(start, goal)?;
        query.clear(start, goal)
    }

    /// Проверяет прямой проход, иначе ищет обход по восьми соседям с учётом
    /// радиуса и сокращает его до отрезков с проверенным зазором. Результат
    /// содержит центры клеток. Прямой путь обходится без очереди A*.
    ///
    /// Бюджет `checks_left` общий для всех стадий. При исчерпании меньшего
    /// из `max_nodes` и [`Self::MAX_CIRCLE_NODES`] поиск возвращает
    /// [`TileNavOutcome2d::BudgetExhausted`]. Частичный путь не выдаётся.
    ///
    /// # Errors
    ///
    /// Те же, что у [`Self::is_segment_clear`], включая нехватку проверок
    /// во время сокращения маршрута.
    pub fn find_path_for_circle(
        &self,
        start: [u32; 2],
        goal: [u32; 2],
        radius: f32,
        max_nodes: usize,
        checks_left: &mut usize,
    ) -> Result<TileNavSearch2d, TileNavUpdateError2d> {
        let mut query = Query::new(self, radius, checks_left)?;
        let (first, last) = self.endpoints(start, goal)?;
        let direct = |outcome| TileNavSearch2d {
            outcome,
            stats: TileNavStats2d::default(),
        };
        if !query.clear(start, start)? || (first != last && !query.clear(goal, goal)?) {
            return Ok(direct(TileNavOutcome2d::Unreachable));
        }
        if first == last {
            return Ok(direct(TileNavOutcome2d::Found(vec![start])));
        }
        if query.clear(start, goal)? {
            return Ok(direct(TileNavOutcome2d::Found(vec![start, goal])));
        }
        let mut result = self.search::<true, _>(
            first,
            last,
            max_nodes.min(Self::MAX_CIRCLE_NODES),
            query.steps(),
        )?;
        if let TileNavOutcome2d::Found(path) = &mut result.outcome {
            query.shorten(path)?;
        }
        Ok(result)
    }

    fn endpoints(&self, a: Cell, b: Cell) -> Result<(usize, usize), TileNavUpdateError2d> {
        self.index(a)
            .zip(self.index(b))
            .ok_or(TileNavUpdateError2d::OutOfBounds)
    }
}

struct Query<'a> {
    grid: &'a TileNavGrid2d,
    radius: f32,
    pad: u32,
    band: u32,
    left: &'a mut usize,
    maximum: usize,
    stop: usize,
}

impl<'a> Query<'a> {
    fn new(
        grid: &'a TileNavGrid2d,
        radius: f32,
        left: &'a mut usize,
    ) -> Result<Self, TileNavUpdateError2d> {
        if !radius.is_finite() || radius < 0.0 {
            return Err(TileNavUpdateError2d::InvalidRadius);
        }
        let maximum = (*left).min(TileNavGrid2d::MAX_CIRCLE_CHECKS);
        let (pad, band) = geometry::cell_bounds(radius);
        Ok(Self {
            grid,
            radius,
            pad,
            band,
            maximum,
            stop: *left - maximum,
            left,
        })
    }

    fn open(&mut self, index: usize) -> Result<bool, TileNavUpdateError2d> {
        if *self.left == self.stop {
            return Err(TileNavUpdateError2d::CheckLimit {
                maximum: self.maximum,
            });
        }
        *self.left -= 1;
        Ok(self.grid.open(index))
    }

    fn shorten(&mut self, path: &mut Vec<Cell>) -> Result<(), TileNavUpdateError2d> {
        let last = path.len() - 1;
        let mut anchor = 0;
        let mut write = 0;
        while anchor < last {
            // Удваиваем длину пробы, чтобы не перечитывать длинный проход
            // для каждой следующей клетки. Сохраняем только проверенный отрезок.
            let mut next = anchor + 1;
            while next < last {
                let mut end = (next + (next - anchor)).min(last);
                if self.clear(path[anchor], path[end])? {
                    next = end;
                    continue;
                }
                while next + 1 < end {
                    let mid = next + (end - next) / 2;
                    if self.clear(path[anchor], path[mid])? {
                        next = mid;
                    } else {
                        end = mid;
                    }
                }
                break;
            }
            // Видимость вдоль ломаной не монотонна. Более далёкая точка
            // может сделать предыдущий поворот лишним. Прямой путь от
            // начала до цели уже проверен до A*.
            while write > 0 && (write != 1 || next != last) {
                if !self.clear(path[write - 1], path[next])? {
                    break;
                }
                write -= 1;
            }
            write += 1;
            path[write] = path[next];
            anchor = next;
        }
        path.truncate(write + 1);
        // У агента могут остаться три точки после обхода в тысячи клеток.
        path.shrink_to_fit();
        Ok(())
    }
}
