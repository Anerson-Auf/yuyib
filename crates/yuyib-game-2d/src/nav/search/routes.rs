//! Direct addressing for small, sufficiently budgeted searches. Keep the
//! original sparse representation on large maps and small scan budgets.

use super::Route;
use std::collections::{HashMap, hash_map::Entry};

const MAX_DIRECT: usize = 16_384;
const PAGE: usize = 64;

// The largest possible simple path costs at most 14 * MAX_DIRECT.
// Zero means unseen, so even the start cell at index 0 has a unique key.
#[derive(Clone, Copy, Default)]
pub(super) struct Compact {
    cost: u32,
    parent_plus_one: u32,
}

impl From<Route> for Compact {
    fn from(value: Route) -> Self {
        debug_assert!(value.parent < MAX_DIRECT && value.cost <= 14 * MAX_DIRECT as u64);
        Self {
            cost: value.cost as u32,
            parent_plus_one: value.parent as u32 + 1,
        }
    }
}

pub(super) enum Routes {
    Direct {
        pages: Vec<Option<Box<[Compact; PAGE]>>>,
        len: usize,
    },
    Sparse(HashMap<usize, Route>),
}

impl Routes {
    pub(super) fn new(cells: usize, budget: usize, first: usize) -> Self {
        let start = Route {
            cost: 0,
            parent: first,
        };
        if cells > MAX_DIRECT || cells > budget.saturating_mul(4) {
            return Self::Sparse(HashMap::from([(first, start)]));
        }
        // At most 256 page pointers. Only accepted cells allocate pages.
        let mut pages = vec![None; cells.div_ceil(PAGE)];
        let mut initial = Box::new([Compact::default(); PAGE]);
        initial[first % PAGE] = start.into();
        pages[first / PAGE] = Some(initial);
        Self::Direct { pages, len: 1 }
    }

    pub(super) fn len(&self) -> usize {
        match self {
            Self::Direct { len, .. } => *len,
            Self::Sparse(routes) => routes.len(),
        }
    }

    /// Called only for queued cells or their parents.
    pub(super) fn known(&self, index: usize) -> Route {
        match self {
            Self::Direct { pages, .. } => {
                let route = pages[index / PAGE].as_ref().expect("queued page")[index % PAGE];
                Route {
                    cost: u64::from(route.cost),
                    parent: route.parent_plus_one as usize - 1,
                }
            }
            Self::Sparse(routes) => routes[&index],
        }
    }

    // Only test geometry after cost. Circle queries charge every check,
    // so probing an already settled cell would change the caller's budget.
    pub(super) fn improve<E>(
        &mut self,
        index: usize,
        route: Route,
        test: impl FnOnce() -> Result<bool, E>,
    ) -> Result<bool, E> {
        match self {
            Self::Sparse(routes) => {
                let slot = routes.entry(index);
                if matches!(&slot, Entry::Occupied(old) if old.get().cost <= route.cost) || !test()?
                {
                    return Ok(false);
                }
                slot.insert_entry(route);
            }
            Self::Direct { pages, len } => {
                let page = &mut pages[index / PAGE];
                let offset = index % PAGE;
                if let Some(old) = page.as_ref().map(|p| p[offset])
                    && old.parent_plus_one != 0
                    && u64::from(old.cost) <= route.cost
                {
                    return Ok(false);
                }
                if !test()? {
                    return Ok(false);
                }
                let slot =
                    &mut page.get_or_insert_with(|| Box::new([Compact::default(); PAGE]))[offset];
                *len += usize::from(slot.parent_plus_one == 0);
                *slot = route.into();
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touched_pages_only_and_fallible_clearance_before_allocation() {
        let mut routes = Routes::new(MAX_DIRECT, MAX_DIRECT / 4, 0);
        fn count(routes: &Routes) -> usize {
            let Routes::Direct { pages, .. } = routes else {
                panic!("expected direct table")
            };
            pages.iter().flatten().count()
        }
        let route = Route {
            parent: 0,
            cost: 10,
        };
        assert_eq!(count(&routes), 1);
        assert_eq!(routes.known(0).parent, 0);
        assert_eq!(routes.improve(PAGE, route, || Err(17)), Err(17));
        assert_eq!(
            routes.improve(PAGE, route, || Ok::<_, ()>(false)),
            Ok(false)
        );
        assert_eq!(count(&routes), 1);
        assert_eq!(routes.improve(PAGE, route, || Ok::<_, ()>(true)), Ok(true));
        assert_eq!(count(&routes), 2);
        assert_eq!(routes.improve(PAGE, route, || Err(8)), Ok(false));
        assert_eq!(
            routes.improve(
                PAGE,
                Route {
                    cost: 7,
                    parent: MAX_DIRECT - 1
                },
                || Ok::<_, ()>(true)
            ),
            Ok(true)
        );
        assert_eq!(routes.len(), 2);
        assert_eq!(routes.known(PAGE).cost, 7);
        assert_eq!(routes.known(PAGE).parent, MAX_DIRECT - 1);
        for (area, limit) in [
            (MAX_DIRECT, MAX_DIRECT / 4 - 1),
            (MAX_DIRECT + 1, usize::MAX),
            (usize::MAX, 1),
        ] {
            assert!(matches!(
                Routes::new(area, limit, area - 1),
                Routes::Sparse(_)
            ));
        }
    }
}
