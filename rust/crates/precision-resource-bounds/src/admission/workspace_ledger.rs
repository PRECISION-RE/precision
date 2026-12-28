use std::cell::{Cell, RefCell};
use std::sync::atomic::Ordering;

use precision_wire_model::SourceScratchLedger;

use super::shared_memory_counter::SharedMemoryCounter;

/// The accounting state shared by borrowed and independently owned reservations.
#[derive(Debug, Default)]
pub(super) struct WorkspaceLedger {
    pub(super) retained: Cell<u64>,
    pub(super) shared: RefCell<Option<SharedMemoryCounter>>,
}

impl WorkspaceLedger {
    #[expect(
        clippy::expect_used,
        reason = "a workspace releases no more than it retained"
    )]
    pub(super) fn release(&self, bytes: u64) {
        if bytes == 0 {
            return;
        }
        let shared = self.shared.borrow();
        if let Some(counter) = shared.as_ref() {
            counter
                .retained()
                .try_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                    current.checked_sub(bytes)
                })
                .expect("released scratch exceeds retained bytes");
            return;
        }
        let remaining = self.retained.get().checked_sub(bytes);
        debug_assert!(
            remaining.is_some(),
            "released scratch exceeds retained bytes"
        );
        self.retained.set(remaining.unwrap_or(0));
    }
}

impl SourceScratchLedger for WorkspaceLedger {
    fn retire_source_debit(&self, bytes: u64) {
        self.release(bytes);
    }
}
