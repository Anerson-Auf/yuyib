//! Byte-limited LRU for decoded source GIDs and verified cooked pages.

use std::{collections::BTreeMap, mem::size_of_val};

pub(super) struct ChunkCache<T> {
    entries: BTreeMap<(u64, usize), Box<[T]>>,
    budget: usize,
    used: usize,
    tick: u64,
}

impl<T> ChunkCache<T> {
    pub fn new(budget: usize) -> Self {
        Self {
            entries: BTreeMap::new(),
            budget,
            used: 0,
            tick: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn bytes(&self) -> usize {
        self.used
    }

    pub fn contains(&self, id: usize, last_used: u64) -> bool {
        self.entries.contains_key(&(last_used, id))
    }

    pub fn take(&mut self, id: usize, last_used: u64) -> Option<Box<[T]>> {
        let data = self.entries.remove(&(last_used, id))?;
        self.used -= size_of_val(&*data);
        Some(data)
    }

    // Call after taking a hit or reading a miss. Refresh hits before inserting
    // misses to keep a backward scroll from displacing its own working set.
    pub fn retain(&mut self, id: usize, last_used: &mut u64, data: Box<[T]>) -> usize {
        let cost = size_of_val(&*data);
        if cost > self.budget || cost == 0 {
            return 0;
        }
        let mut evicted = 0;
        if self.tick == u64::MAX {
            evicted = self.entries.len();
            self.entries.clear();
            self.used = 0;
            self.tick = 0;
        }
        while self.used > self.budget - cost {
            let (_, old) = self.entries.pop_first().expect("non-empty byte budget");
            self.used -= size_of_val(&*old);
            evicted += 1;
        }
        self.tick += 1;
        *last_used = self.tick;
        self.entries.insert((self.tick, id), data);
        self.used += cost;
        evicted
    }
}
