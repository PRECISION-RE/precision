use std::cell::Cell;

use precision_wire_model::{ReleaseToken, ScratchAccount, ScratchRefusal};

#[derive(Debug, Default)]
pub(crate) struct SourceAccount(Cell<u64>);

impl SourceAccount {
    pub(crate) fn retained(&self) -> u64 {
        self.0.get()
    }
}

impl ScratchAccount for SourceAccount {
    fn reserve(
        &self,
        count: u64,
        element_size: u64,
    ) -> Result<precision_wire_model::SourceScratchReceipt, ScratchRefusal> {
        let bytes = count.checked_mul(element_size).ok_or(ScratchRefusal)?;
        self.0
            .set(self.0.get().checked_add(bytes).ok_or(ScratchRefusal)?);
        Ok(precision_wire_model::SourceScratchReceipt::raw())
    }

    fn release(&self, _: ReleaseToken, count: u64, element_size: u64) {
        self.0.set(self.0.get() - count * element_size);
    }

    fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
        Ok(())
    }
}
