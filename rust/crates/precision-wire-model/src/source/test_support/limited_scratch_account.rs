use std::cell::Cell;

use crate::{ReleaseToken, ScratchAccount, ScratchRefusal};

/// Bounded account for tests against this crate's local trait instance.
#[derive(Debug, bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub(crate) struct LimitedScratchAccount {
    limit: u64,
    #[builder(default)]
    reserved: Cell<u64>,
    #[builder(default)]
    releases: Cell<u32>,
    #[builder(default)]
    refusal: Cell<Option<(u64, u64)>>,
}

impl LimitedScratchAccount {
    /// Starts an empty account with the given byte allowance.
    pub(crate) fn new(limit: u64) -> Self {
        Self::builder().limit(limit).build()
    }

    /// Bytes retained by live grants.
    pub(crate) fn retained(&self) -> u64 {
        self.reserved.get()
    }

    /// Completed grant releases.
    pub(crate) fn releases(&self) -> u32 {
        self.releases.get()
    }

    /// Live and additional bytes at the latest capacity refusal.
    pub(crate) fn refusal(&self) -> Option<(u64, u64)> {
        self.refusal.get()
    }
}

impl ScratchAccount for LimitedScratchAccount {
    fn reserve(
        &self,
        count: u64,
        element_size: u64,
    ) -> Result<crate::SourceScratchReceipt, ScratchRefusal> {
        let bytes = count.checked_mul(element_size).ok_or(ScratchRefusal)?;
        let total = self
            .reserved
            .get()
            .checked_add(bytes)
            .ok_or(ScratchRefusal)?;
        if total > self.limit {
            self.refusal.set(Some((self.reserved.get(), bytes)));
            return Err(ScratchRefusal);
        }
        self.reserved.set(total);
        Ok(crate::SourceScratchReceipt::raw())
    }

    fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
        Ok(())
    }

    fn release(&self, _: ReleaseToken, count: u64, element_size: u64) {
        let bytes = count * element_size;
        self.reserved
            .set(self.reserved.get().checked_sub(bytes).unwrap());
        self.releases.set(self.releases.get() + 1);
    }
}
