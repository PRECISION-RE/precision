use std::cell::{Cell, RefCell};

use precision_wire_model::{ReleaseToken, ScratchAccount, ScratchRefusal};

/// Reservation trace of one unit-test caller.
#[derive(Debug, Default)]
pub(crate) struct ScratchLedger {
    retained: Cell<u64>,
    additions: RefCell<Vec<u64>>,
}

impl ScratchLedger {
    pub(crate) fn reserved(&self, bytes: u64) -> bool {
        self.additions.borrow().contains(&bytes)
    }

    pub(crate) fn reservation(&self, index: usize) -> Option<u64> {
        self.additions.borrow().get(index).copied()
    }

    pub(crate) fn retained(&self) -> u64 {
        self.retained.get()
    }
}

impl ScratchAccount for ScratchLedger {
    fn reserve(
        &self,
        count: u64,
        element_size: u64,
    ) -> Result<precision_wire_model::SourceScratchReceipt, ScratchRefusal> {
        let bytes = count.checked_mul(element_size).ok_or(ScratchRefusal)?;
        let total = self
            .retained
            .get()
            .checked_add(bytes)
            .ok_or(ScratchRefusal)?;
        self.additions.borrow_mut().push(bytes);
        self.retained.set(total);
        Ok(precision_wire_model::SourceScratchReceipt::raw())
    }

    fn release(&self, _token: ReleaseToken, count: u64, element_size: u64) {
        self.retained
            .set(self.retained.get() - count * element_size);
    }

    fn admit_entries(&self, _count: u64) -> Result<(), ScratchRefusal> {
        Ok(())
    }
}
