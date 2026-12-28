use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

pub(crate) use report_slot::ReportSlot;

mod report_slot;
#[cfg(test)]
mod tests;

/// Time a query waits for the read of another before it asks whether its own budget ended.
const WAIT_SLICE: Duration = Duration::from_millis(10);

/// One slot for each set of report parameters gives a single query the turn to read.
///
/// A slot names the report its latest read returned for as long as a query holds that report.
/// A report the cache does not keep is therefore still decoded once for the queries in flight.
pub(crate) struct ReportSlots<K, V> {
    slots: Mutex<HashMap<K, Arc<ReportSlot<V>>>>,
}

impl<K, V> Default for ReportSlots<K, V> {
    fn default() -> Self {
        Self {
            slots: Mutex::new(HashMap::new()),
        }
    }
}

impl<K: Clone + Eq + Hash, V> ReportSlots<K, V> {
    /// The slot of `key`, once the slots nobody holds and whose report is gone are dropped.
    pub(crate) fn slot(&self, key: &K) -> Arc<ReportSlot<V>> {
        let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
        slots.retain(|_, slot| Arc::strong_count(slot) > 1 || slot.latest().is_some());
        Arc::clone(slots.entry(key.clone()).or_default())
    }
}
