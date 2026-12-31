//! A* хранит только обнаруженную часть сетки. Допустимость шага задаёт запрос.

use std::{
    cmp::Ordering,
    collections::{BinaryHeap, HashMap, hash_map::Entry},
};

use super::{TileNavError2d, TileNavGrid2d};

/// Итог поиска по сетке.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TileNavOutcome2d {
    /// Путь с обоими концами. Для круга содержит точки поворота после сокращения.
    Found(Vec<[u32; 2]>),
    /// Вход или цель закрыты либо очередь исчерпана без пути.
    Unreachable,
    /// Поиск остановлен по лимиту. Достижимость цели ещё неизвестна.
    BudgetExhausted,
}

/// Диагностика одного поиска. Все счётчики относятся только к этому вызову.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TileNavStats2d {
    /// Извлечения из очереди, включая цель и устаревшие записи. Для точки
    /// старт на цели стоит один узел. Прямой проход круга не запускает A*.
    pub processed: usize,
    /// Сколько из извлечённых записей устарело из-за более короткого пути.
    pub stale: usize,
    /// Число различных клеток, для которых записана стоимость.
    pub discovered: usize,
    /// Наибольшее число одновременно ожидающих записей.
    pub peak_frontier: usize,
}

/// Результат и измеренная работа A*.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TileNavSearch2d {
    /// Путь или причина остановки.
    pub outcome: TileNavOutcome2d,
    /// Счётчики работы поиска.
    pub stats: TileNavStats2d,
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct Node {
    cost: u64,
    heuristic: u64,
    index: usize,
}

impl Ord for Node {
    fn cmp(&self, other: &Self) -> Ordering {
        // При равенстве оценок сохраняем прежний выбор меньшего остатка и большего индекса.
        let estimate = |n: &Self| n.cost + n.heuristic;
        estimate(other)
            .cmp(&estimate(self))
            .then_with(|| other.heuristic.cmp(&self.heuristic))
            .then_with(|| self.index.cmp(&other.index))
    }
}

impl PartialOrd for Node {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

struct Route {
    cost: u64,
    parent: usize,
}

fn distance<const DIAGONALS: bool>([x, y]: [u32; 2], goal: [u32; 2]) -> u64 {
    let dx = u64::from(x.abs_diff(goal[0]));
    let dy = u64::from(y.abs_diff(goal[1]));
    if DIAGONALS {
        10 * dx.max(dy) + 4 * dx.min(dy)
    } else {
        dx + dy
    }
}

fn reconstruct(routes: &HashMap<usize, Route>, mut index: usize, width: usize) -> Vec<[u32; 2]> {
    let mut path = Vec::new();
    loop {
        path.push([(index % width) as u32, (index / width) as u32]);
        let parent = routes[&index].parent;
        if parent == index {
            break;
        }
        index = parent;
    }
    path.reverse();
    path
}

impl TileNavGrid2d {
    /// A* по четырём сторонам. Возвращает путь вместе с началом и концом.
    /// При недоступной клетке или отсутствии пути возвращает `None`.
    /// Для работы в пределах кадра используйте [`Self::find_path_bounded`].
    #[must_use]
    pub fn find_path(&self, start: [u32; 2], goal: [u32; 2]) -> Option<Vec<[u32; 2]>> {
        match self
            .find_path_bounded(start, goal, usize::MAX)
            .ok()?
            .outcome
        {
            TileNavOutcome2d::Found(path) => Some(path),
            TileNavOutcome2d::Unreachable | TileNavOutcome2d::BudgetExhausted => None,
        }
    }

    /// Ограничивает число извлечений из очереди. Закрытая конечная точка
    /// известна без поиска. Для пути из одной клетки нужен один узел.
    /// Нулевой бюджет не создаёт очередь. Частичный маршрут не возвращается.
    ///
    /// # Errors
    ///
    /// [`TileNavError2d::OutOfBounds`] при выходе начала или цели за границу сетки.
    pub fn find_path_bounded(
        &self,
        start: [u32; 2],
        goal: [u32; 2],
        max_nodes: usize,
    ) -> Result<TileNavSearch2d, TileNavError2d> {
        self.find_path_where(start, goal, max_nodes, |_| true)
    }

    /// Applies a per-query movement rule in addition to the grid's walls
    /// and temporary obstacles. The rule covers both endpoints and must be
    /// stable during the search. For example, use it to keep a route on
    /// explored tiles without cloning the map or modifying other agents.
    ///
    /// # Errors
    ///
    /// Returns [`TileNavError2d::OutOfBounds`] before invoking the predicate
    /// when either endpoint is outside the grid.
    pub fn find_path_where(
        &self,
        start: [u32; 2],
        goal: [u32; 2],
        max_nodes: usize,
        allowed: impl Fn([u32; 2]) -> bool,
    ) -> Result<TileNavSearch2d, TileNavError2d> {
        let first = self.index(start).ok_or(TileNavError2d::OutOfBounds)?;
        let last = self.index(goal).ok_or(TileNavError2d::OutOfBounds)?;
        if !self.open(first) || !self.open(last) || !allowed(start) || !allowed(goal) {
            return Ok(TileNavSearch2d {
                outcome: TileNavOutcome2d::Unreachable,
                stats: TileNavStats2d::default(),
            });
        }
        self.search::<false, _>(first, last, max_nodes, |_, cell, index| {
            Ok(self.open(index) && allowed(cell))
        })
    }

    // Оба конца уже проверены вызывающим кодом. Для обычного поиска сохраняем
    // четыре шага единичной стоимости и прежний порядок разбора ничьих.
    pub(super) fn search<const DIAGONALS: bool, E>(
        &self,
        first: usize,
        last: usize,
        max_nodes: usize,
        mut can_step: impl FnMut([u32; 2], [u32; 2], usize) -> Result<bool, E>,
    ) -> Result<TileNavSearch2d, E> {
        use TileNavOutcome2d::{BudgetExhausted, Found, Unreachable};

        let mut stats = TileNavStats2d::default();
        if max_nodes == 0 {
            return Ok(TileNavSearch2d {
                outcome: BudgetExhausted,
                stats,
            });
        }
        let width = self.grid[0] as usize;
        let cell = |i: usize| {
            [i % width, i / width].map(|n| u32::try_from(n).expect("cell in validated grid"))
        };
        let start = cell(first);
        let goal = cell(last);
        if first == last {
            return Ok(TileNavSearch2d {
                outcome: Found(vec![start]),
                stats: TileNavStats2d {
                    processed: 1,
                    discovered: 1,
                    peak_frontier: 0,
                    stale: 0,
                },
            });
        }
        let mut queue = BinaryHeap::from([Node {
            cost: 0,
            heuristic: distance::<DIAGONALS>(start, goal),
            index: first,
        }]);
        let mut routes = HashMap::from([(
            first,
            Route {
                cost: 0,
                parent: first,
            },
        )]);
        stats.peak_frontier = 1;
        let outcome = loop {
            if queue.is_empty() {
                break Unreachable;
            }
            if stats.processed == max_nodes {
                break BudgetExhausted;
            }
            let node = queue.pop().expect("nonempty frontier");
            stats.processed += 1;
            if routes[&node.index].cost != node.cost {
                stats.stale += 1;
                continue;
            }
            if node.index == last {
                break Found(reconstruct(&routes, last, width));
            }
            let [x, y] = cell(node.index);
            // При нуле wrapping_sub даёт u32::MAX за границей любой сетки.
            let neighbors = [
                [x.wrapping_sub(1), y],
                [x + 1, y],
                [x, y.wrapping_sub(1)],
                [x, y + 1],
                [x.wrapping_sub(1), y.wrapping_sub(1)],
                [x + 1, y.wrapping_sub(1)],
                [x.wrapping_sub(1), y + 1],
                [x + 1, y + 1],
            ];
            for &next in &neighbors[..if DIAGONALS { 8 } else { 4 }] {
                let Some(index) = self.index(next) else {
                    continue;
                };
                let cost = node.cost + distance::<DIAGONALS>([x, y], next);
                let route = routes.entry(index);
                if matches!(&route, Entry::Occupied(old) if old.get().cost <= cost)
                    || !can_step([x, y], next, index)?
                {
                    continue;
                }
                route.insert_entry(Route {
                    cost,
                    parent: node.index,
                });
                queue.push(Node {
                    cost,
                    heuristic: distance::<DIAGONALS>(next, goal),
                    index,
                });
            }
            stats.peak_frontier = stats.peak_frontier.max(queue.len());
        };
        stats.discovered = routes.len();
        Ok(TileNavSearch2d { outcome, stats })
    }
}
