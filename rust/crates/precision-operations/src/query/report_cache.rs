use std::hash::Hash;

use lru::LruCache;
use precision_resource_bounds::{ResourceBound, ResourceBounds};

#[cfg(test)]
mod tests;

/// Values kept between queries with their size, bounded in number and bytes.
///
/// The least recently used value is dropped first.
pub(crate) struct ReportCache<K, V> {
    kept: LruCache<K, (V, u64)>,
    bytes: u64,
}

impl<K: Hash + Eq, V: Clone> Default for ReportCache<K, V> {
    fn default() -> Self {
        Self {
            kept: LruCache::unbounded(),
            bytes: 0,
        }
    }
}

impl<K: Hash + Eq, V: Clone> ReportCache<K, V> {
    /// The value kept under `key`, which becomes the most recently used.
    pub(crate) fn get(&mut self, key: &K) -> Option<V> {
        self.kept.get(key).map(|(value, _)| value.clone())
    }

    /// Drops the value kept under `key`.
    pub(crate) fn remove(&mut self, key: &K) {
        if let Some((_, bytes)) = self.kept.pop(key) {
            self.bytes = self.bytes.saturating_sub(bytes);
        }
    }

    /// Keeps `value` of `bytes` under `key`, dropping the least recently used ones beyond either bound.
    ///
    /// Returns whether the value is kept: one larger than the memory bound, or a count bound of zero, keeps nothing.
    pub(crate) fn keep(&mut self, key: K, value: V, bytes: u64, bounds: &ResourceBounds) -> bool {
        self.remove(&key);
        let count = bounds.limit(ResourceBound::QueryReports);
        let memory = bounds.limit(ResourceBound::QueryReportMemory);
        if count == 0 || bytes > memory {
            return false;
        }
        while self.kept.len() as u64 >= count || self.bytes > memory - bytes {
            let Some((_, (_, dropped))) = self.kept.pop_lru() else {
                break;
            };
            self.bytes = self.bytes.saturating_sub(dropped);
        }
        self.kept.put(key, (value, bytes));
        self.bytes = self.bytes.saturating_add(bytes);
        true
    }
}
