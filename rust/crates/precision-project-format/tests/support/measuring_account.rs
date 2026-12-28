//! A source account that measures what a scenario holds, then bounds the same scenario to it.

use std::cell::Cell;

use precision_fixtures::SourceScratchAccount;
use precision_wire_model::{ReleaseToken, ScratchAccount, ScratchRefusal, SourceScratchReceipt};

/// Bounded fixture account that records the most its live grants held.
#[derive(Debug)]
pub(super) struct MeasuringAccount {
    account: SourceScratchAccount,
    peak: Cell<u64>,
}

impl MeasuringAccount {
    fn new(limit: u64) -> Self {
        Self {
            account: SourceScratchAccount::new(limit),
            peak: Cell::new(0),
        }
    }

    /// Retained and requested bytes of the latest limit refusal.
    pub(super) fn refusal(&self) -> Option<(u64, u64)> {
        self.account.refusal()
    }
}

impl ScratchAccount for MeasuringAccount {
    fn reserve(&self, count: u64, size: u64) -> Result<SourceScratchReceipt, ScratchRefusal> {
        let receipt = self.account.reserve(count, size)?;
        self.peak.set(self.peak.get().max(self.account.retained()));
        Ok(receipt)
    }

    fn release(&self, token: ReleaseToken, count: u64, size: u64) {
        self.account.release(token, count, size);
    }

    fn admit_entries(&self, count: u64) -> Result<(), ScratchRefusal> {
        self.account.admit_entries(count)
    }
}

/// Runs `scenario` on an unbounded account, then on one bounded to the peak the first run held.
///
/// The scenario asserts its own outcomes, so both runs reach the same ones.
///
/// # Panics
///
/// When a run leaves a grant held, or the bounded run holds more than the measured peak.
pub(super) fn within_its_own_peak(scenario: impl Fn(&MeasuringAccount)) {
    let measured = MeasuringAccount::new(u64::MAX);
    scenario(&measured);
    assert_eq!(measured.account.retained(), 0, "a grant outlives its owner");
    let bounded = MeasuringAccount::new(measured.peak.get());
    scenario(&bounded);
    assert_eq!(bounded.account.retained(), 0, "a grant outlives its owner");
    assert_eq!(bounded.peak.get(), measured.peak.get());
}
