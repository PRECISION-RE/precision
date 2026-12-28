use std::sync::atomic::{AtomicU64, Ordering};

use crate::JournalError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct JournalInstanceId(u64);

impl JournalInstanceId {
    pub(super) fn new() -> Result<Self, JournalError> {
        static ISSUED: AtomicU64 = AtomicU64::new(0);
        let prior = ISSUED
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |prior| {
                prior.checked_add(1)
            })
            .map_err(|_| JournalError::JournalInstanceIdentityExhausted)?;
        Ok(Self(prior + 1))
    }
}
