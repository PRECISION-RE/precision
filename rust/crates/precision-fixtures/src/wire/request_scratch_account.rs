use std::cell::Cell;

use super::SourceScratchAccount;
use precision_wire_model::{ReleaseToken, ScratchAccount, ScratchRefusal};

/// Original scratch account with one optional reservation ordinal refused.
#[derive(Debug, bon::Builder)]
pub struct RequestScratchAccount {
    account: SourceScratchAccount,
    refused_request: Option<usize>,
    #[builder(default)]
    requests: Cell<usize>,
    #[builder(default)]
    refused: Cell<bool>,
}

impl RequestScratchAccount {
    /// Reservation attempts, including the refused ordinal.
    #[must_use]
    pub fn requests(&self) -> usize {
        self.requests.get()
    }

    /// Bytes retained by live original-account grants.
    #[must_use]
    pub fn retained(&self) -> u64 {
        self.account.retained()
    }

    /// Whether the configured ordinal was reached and refused.
    #[must_use]
    pub fn refused(&self) -> bool {
        self.refused.get()
    }
}

impl ScratchAccount for RequestScratchAccount {
    fn reserve(
        &self,
        count: u64,
        size: u64,
    ) -> Result<precision_wire_model::SourceScratchReceipt, ScratchRefusal> {
        let request = self.requests.get() + 1;
        self.requests.set(request);
        if self.refused_request == Some(request) {
            self.refused.set(true);
            return Err(ScratchRefusal);
        }
        self.account.reserve(count, size)
    }

    fn release(&self, token: ReleaseToken, count: u64, size: u64) {
        self.account.release(token, count, size);
    }

    fn admit_entries(&self, count: u64) -> Result<(), ScratchRefusal> {
        self.account.admit_entries(count)
    }
}
