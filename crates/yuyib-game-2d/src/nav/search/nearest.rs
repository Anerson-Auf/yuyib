use std::collections::VecDeque;

use super::{
    Route, Routes, TileNavGrid2d, TileNavOutcome2d, TileNavSearch2d, TileNavStats2d, reconstruct,
};
use crate::TileNavUpdateError2d;

impl TileNavGrid2d {
    /// Кратчайший путь от `start` до первой достижимой клетки, подходящей
    /// под `target`. Путь включает оба конца. Поиск в ширину добавляет соседей
    /// в очередь слева, справа, сверху, снизу. При равенстве расстояний
    /// побеждает первая извлечённая цель в этом порядке обхода.
    ///
    /// `allowed` ограничивает проход по свободным клеткам, включая старт.
    /// Оба предиката должны быть стабильны на время запроса. `target` вызывается
    /// ровно один раз на каждую обработанную клетку, только после проверки
    /// проходимости и списания узла из `max_nodes`.
    ///
    /// Закрытый старт или исчерпанная очередь дают [`TileNavOutcome2d::Unreachable`].
    /// При нехватке узлов возвращается [`TileNavOutcome2d::BudgetExhausted`]
    /// без частичного пути. Совпадение на старте требует одного узла.
    ///
    /// # Errors
    ///
    /// [`TileNavUpdateError2d::OutOfBounds`] при старте вне сетки, до вызова предикатов.
    ///
    /// # Examples
    ///
    /// ```
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// use yuyib_game_2d::{TileCollision2d, TileNavGrid2d, TileNavOutcome2d};
    ///
    /// let floor = TileCollision2d::new([6, 2], vec![false; 12])?;
    /// let nav = TileNavGrid2d::from_collision([6, 2], &floor)?;
    /// let known = |cell| cell != [1, 0];
    /// let goal = |cell| cell == [0, 0] || cell == [5, 0];
    /// let result = nav.find_nearest_where([2, 0], 12, known, goal)?;
    /// // До левой цели в обход неизвестной клетки четыре шага, до правой три.
    /// assert_eq!(result.outcome, TileNavOutcome2d::Found(vec![[2, 0], [3, 0], [4, 0], [5, 0]]));
    /// # Ok(())
    /// # }
    /// ```
    pub fn find_nearest_where(
        &self,
        start: [u32; 2],
        max_nodes: usize,
        allowed: impl Fn([u32; 2]) -> bool,
        target: impl Fn([u32; 2]) -> bool,
    ) -> Result<TileNavSearch2d, TileNavUpdateError2d> {
        use TileNavOutcome2d::{BudgetExhausted, Found, Unreachable};

        let first = self.index(start).ok_or(TileNavUpdateError2d::OutOfBounds)?;
        let empty = |outcome| TileNavSearch2d {
            outcome,
            stats: TileNavStats2d::default(),
        };
        if !self.open(first) || !allowed(start) {
            return Ok(empty(Unreachable));
        }
        if max_nodes == 0 {
            return Ok(empty(BudgetExhausted));
        }

        // Первое извлечение учитываем без выделения очереди и индекса, как в A*.
        let mut stats = TileNavStats2d {
            processed: 1,
            discovered: 1,
            ..Default::default()
        };
        if target(start) {
            return Ok(TileNavSearch2d {
                outcome: Found(vec![start]),
                stats,
            });
        }

        let width = self.grid[0] as usize;
        let mut routes = Routes::new(width * self.grid[1] as usize, max_nodes, first);
        let mut queue = VecDeque::new();
        stats.peak_frontier = 1;
        let mut cell = start;
        let mut parent = first;
        let outcome = loop {
            let [x, y] = cell;
            let step = Route {
                cost: routes.known(parent).cost + 1,
                parent,
            };
            // Единичная цена и FIFO гарантируют кратчайший путь уже при
            // первом добавлении. Равная цена не меняет родителя в Routes.
            for next in [
                [x.wrapping_sub(1), y],
                [x + 1, y],
                [x, y.wrapping_sub(1)],
                [x, y + 1],
            ] {
                let Some(index) = self.index(next) else {
                    continue;
                };
                if routes.improve::<TileNavUpdateError2d>(index, step, || {
                    Ok(self.open(index) && allowed(next))
                })? {
                    queue.push_back(next);
                }
            }
            stats.peak_frontier = stats.peak_frontier.max(queue.len());
            if stats.processed == max_nodes && !queue.is_empty() {
                break BudgetExhausted;
            }
            let Some(next) = queue.pop_front() else {
                break Unreachable;
            };
            cell = next;
            stats.processed += 1;
            parent = cell[1] as usize * width + cell[0] as usize;
            if target(cell) {
                break Found(reconstruct(&routes, parent, width));
            }
        };
        stats.discovered = routes.len();
        Ok(TileNavSearch2d { outcome, stats })
    }
}
