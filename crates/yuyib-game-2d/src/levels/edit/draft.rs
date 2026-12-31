//! A rectangular brush already visits cells in history order. Keep that
//! common case linear and promote to a sparse index only for mixed strokes.

use super::{Arc, Cell, Change};
use crate::{TileLevel2d, TileStamp2d};
use std::collections::BTreeMap;

fn key([x, y]: [u32; 2]) -> [u32; 2] {
    [y, x]
}

#[derive(Debug)]
pub(super) enum Draft {
    Rows(Vec<Change>),
    Indexed(BTreeMap<[u32; 2], Cell>),
}

impl Draft {
    pub(super) fn get(&self, cell: [u32; 2]) -> Option<Cell> {
        let k = key(cell);
        match self {
            Self::Rows(rows) => {
                let last = rows.last()?;
                if k > key(last.cell) {
                    return None;
                }
                let index = rows.binary_search_by_key(&k, |c| key(c.cell)).ok()?;
                Some(rows[index].after)
            }
            Self::Indexed(index) => index.get(&k).copied(),
        }
    }

    pub(super) fn stamp(&mut self, cell: [u32; 2], before: Cell, stamp: TileStamp2d) {
        self.put(cell, before, Cell { stamp, ..before });
    }

    pub(super) fn put(&mut self, cell: [u32; 2], before: Cell, after: Cell) {
        if before == after {
            return;
        }
        let k = key(cell);
        match self {
            Self::Indexed(index) => {
                index.insert(k, after);
            }
            Self::Rows(rows) => {
                if rows.last().is_none_or(|last| key(last.cell) < k) {
                    rows.push(Change {
                        cell,
                        before,
                        after,
                    });
                } else if let Ok(index) = rows.binary_search_by_key(&k, |c| key(c.cell)) {
                    // Preserve the original value for Undo and final no-op filtering.
                    rows[index].after = after;
                } else {
                    // Never insert in the middle of a large vector. A flood or
                    // arbitrary brush can switch representations at most once.
                    let mut index: BTreeMap<_, _> =
                        rows.iter().map(|c| (key(c.cell), c.after)).collect();
                    index.insert(k, after);
                    *self = Self::Indexed(index);
                }
            }
        }
    }

    pub(super) fn finish(self, level: &TileLevel2d) -> Arc<[Change]> {
        match self {
            Self::Rows(mut rows) => {
                rows.retain(|c| c.before != c.after);
                rows.into()
            }
            Self::Indexed(index) => index
                .into_iter()
                .filter_map(|([y, x], after)| {
                    let cell = [x, y];
                    let before = level.state(level.index_of(cell).expect("validated cell"));
                    (before != after).then_some(Change {
                        cell,
                        before,
                        after,
                    })
                })
                .collect(),
        }
    }
}
