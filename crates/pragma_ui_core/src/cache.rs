//! The bounded cache: every cache of the UI is one (DECISIONS.md #40).
//!
//! A [`BoundedCache`] holds values with a cost in bytes under a budget; when an insertion would
//! exceed it, the least recently used entries (by frame, then by insertion order) are evicted.
//! Hits, misses, evictions and usage are counted for the report. Eviction order depends only on
//! the sequence of calls (DECISIONS.md #31).

use core::hash::Hash;
use std::collections::HashMap;

use crate::hash::StableBuildHasher;

/// Counters of a cache, for the report.
///
/// ```
/// use pragma_ui_core::cache::CacheCounters;
///
/// assert_eq!(CacheCounters::default().hits, 0);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct CacheCounters {
    /// Lookups that found a value.
    pub hits: u64,
    /// Lookups that did not.
    pub misses: u64,
    /// Entries evicted to stay under the budget.
    pub evictions: u64,
    /// Bytes in use.
    pub bytes: u64,
    /// Entries in use.
    pub entries: u64,
}

#[derive(Debug)]
struct Slot<V> {
    value: V,
    cost: u64,
    used: u64,
    stamp: u64,
}

/// A map with a byte budget and least-recently-used eviction.
///
/// ```
/// use pragma_ui_core::cache::BoundedCache;
///
/// let mut cache = BoundedCache::new(100);
/// cache.insert("a", 1, 60, 0);
/// cache.insert("b", 2, 30, 1);
/// assert_eq!(cache.get(&"a", 2), Some(&1)); // "a" is now the most recently used
/// cache.insert("c", 3, 30, 3); // over budget: "b" goes
/// assert!(cache.get(&"b", 3).is_none());
/// assert_eq!(cache.counters().evictions, 1);
/// ```
#[derive(Debug)]
pub struct BoundedCache<K, V> {
    map: HashMap<K, Slot<V>, StableBuildHasher>,
    budget: u64,
    counters: CacheCounters,
    stamp: u64,
}

impl<K: Hash + Eq + Clone, V> BoundedCache<K, V> {
    /// An empty cache with a budget in bytes.
    #[must_use]
    pub fn new(budget: u64) -> Self {
        Self {
            map: HashMap::with_hasher(StableBuildHasher),
            budget,
            counters: CacheCounters::default(),
            stamp: 0,
        }
    }

    /// The budget in bytes.
    #[must_use]
    pub const fn budget(&self) -> u64 {
        self.budget
    }

    /// Changes the budget; entries over it are evicted by the next insertion.
    pub fn set_budget(&mut self, budget: u64) {
        self.budget = budget;
    }

    /// The counters.
    #[must_use]
    pub const fn counters(&self) -> CacheCounters {
        self.counters
    }

    /// The number of entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Whether the cache is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Looks a value up, marking it used in `frame`.
    pub fn get(&mut self, key: &K, frame: u64) -> Option<&V> {
        match self.map.get_mut(key) {
            Some(slot) => {
                slot.used = slot.used.max(frame);
                self.counters.hits = self.counters.hits.saturating_add(1);
                Some(&slot.value)
            }
            None => {
                self.counters.misses = self.counters.misses.saturating_add(1);
                None
            }
        }
    }

    /// Looks a value up without counting or marking it.
    #[must_use]
    pub fn peek(&self, key: &K) -> Option<&V> {
        self.map.get(key).map(|s| &s.value)
    }

    /// Inserts a value with its cost, evicting least recently used entries first. A value
    /// costing more than the whole budget is not stored. Returns whether it was stored.
    pub fn insert(&mut self, key: K, value: V, cost: u64, frame: u64) -> bool {
        if let Some(old) = self.map.remove(&key) {
            self.counters.bytes = self.counters.bytes.saturating_sub(old.cost);
        }
        if cost > self.budget {
            self.sync_len();
            return false;
        }
        while self.counters.bytes.saturating_add(cost) > self.budget {
            if !self.evict_one() {
                break;
            }
        }
        if self.map.try_reserve(1).is_err() {
            self.sync_len();
            return false;
        }
        self.stamp = self.stamp.wrapping_add(1);
        self.map.insert(
            key,
            Slot {
                value,
                cost,
                used: frame,
                stamp: self.stamp,
            },
        );
        self.counters.bytes = self.counters.bytes.saturating_add(cost);
        self.sync_len();
        true
    }

    /// Removes a value.
    pub fn remove(&mut self, key: &K) -> Option<V> {
        let slot = self.map.remove(key)?;
        self.counters.bytes = self.counters.bytes.saturating_sub(slot.cost);
        self.sync_len();
        Some(slot.value)
    }

    /// Removes everything.
    pub fn clear(&mut self) {
        self.map.clear();
        self.counters.bytes = 0;
        self.sync_len();
    }

    fn sync_len(&mut self) {
        self.counters.entries = u64::try_from(self.map.len()).unwrap_or(u64::MAX);
    }

    fn evict_one(&mut self) -> bool {
        let victim = self
            .map
            .iter()
            .min_by_key(|(_, s)| (s.used, s.stamp))
            .map(|(k, _)| k.clone());
        let Some(key) = victim else {
            return false;
        };
        if let Some(slot) = self.map.remove(&key) {
            self.counters.bytes = self.counters.bytes.saturating_sub(slot.cost);
            self.counters.evictions = self.counters.evictions.saturating_add(1);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        /// Usage never exceeds the budget, and the counters match the content.
        #[test]
        fn stays_under_budget(ops in proptest::collection::vec((0_u8..16, 1_u64..40), 1..200)) {
            let mut c = BoundedCache::new(100);
            for (frame, (k, cost)) in ops.into_iter().enumerate() {
                let frame = frame as u64;
                if c.get(&k, frame).is_none() {
                    c.insert(k, (), cost, frame);
                }
                prop_assert!(c.counters().bytes <= 100);
                prop_assert_eq!(c.counters().entries, c.len() as u64);
            }
        }
    }
}
