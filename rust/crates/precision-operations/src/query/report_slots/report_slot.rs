use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};

use super::WAIT_SLICE;

#[cfg(test)]
mod tests;

/// Queries with the same parameters share one read of their stored report.
#[derive(Debug)]
pub(crate) struct ReportSlot<V> {
    state: Mutex<SlotState<V>>,
    released: Condvar,
}

#[derive(Debug)]
struct SlotState<V> {
    /// Whether a query has the turn to read the report.
    reading: bool,
    latest: Weak<V>,
}

impl<V> Default for ReportSlot<V> {
    fn default() -> Self {
        Self {
            state: Mutex::new(SlotState {
                reading: false,
                latest: Weak::new(),
            }),
            released: Condvar::new(),
        }
    }
}

impl<V> ReportSlot<V> {
    /// The report the latest read returned, while a query holds it.
    ///
    /// No read of another query is waited for.
    pub(crate) fn latest(&self) -> Option<Arc<V>> {
        self.state().latest.upgrade()
    }

    /// Names `report` as the latest of the slot.
    pub(crate) fn set_latest(&self, report: &Arc<V>) {
        self.state().latest = Arc::downgrade(report);
    }

    /// Gives the caller the turn to read the report, waiting for the query that has it.
    ///
    /// `checkpoint` is asked before each wait and ends the wait with its error.
    ///
    /// # Errors
    ///
    /// The error of `checkpoint`.
    pub(crate) fn read_turn<E>(
        &self,
        mut checkpoint: impl FnMut() -> Result<(), E>,
    ) -> Result<ReadTurn<'_, V>, E> {
        let mut state = self.state();
        if state.reading {
            // A checkpoint can run user-supplied code. Keep the report
            // available to readers and let the current turn end meanwhile.
            drop(state);
            checkpoint()?;
            state = self.state();
            while state.reading {
                let (woken, _) = self
                    .released
                    .wait_timeout(state, WAIT_SLICE)
                    .unwrap_or_else(PoisonError::into_inner);
                drop(woken);
                // Even a release can wake a query after its deadline.
                checkpoint()?;
                state = self.state();
            }
        }
        state.reading = true;
        drop(state);
        Ok(ReadTurn { slot: self })
    }

    fn state(&self) -> MutexGuard<'_, SlotState<V>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The turn of one query to read the report of a slot, given back when dropped.
#[derive(Debug)]
pub(crate) struct ReadTurn<'slot, V> {
    slot: &'slot ReportSlot<V>,
}

impl<V> Drop for ReadTurn<'_, V> {
    fn drop(&mut self) {
        self.slot.state().reading = false;
        self.slot.released.notify_all();
    }
}
