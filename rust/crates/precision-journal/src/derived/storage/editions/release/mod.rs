//! Explicit ordinary release of a preceding role that no next role retains.

mod error;
mod prepared_release;
mod prepared_row_removal;

pub(in crate::derived::storage::editions) use error::ReleaseError;
pub(in crate::derived::storage::editions) use prepared_release::PreparedRelease;

use crate::DerivedError;
use crate::derived::accounting::{RowDiff, add};

/// Exact physical figures owned by a deletion-only operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::derived::storage::editions) struct RemovedRows {
    pub(super) deleted: u64,
    pub(super) removed: u64,
}

impl RemovedRows {
    fn combined(self, later: Self) -> Result<Self, DerivedError> {
        Ok(Self {
            deleted: add(self.deleted, later.deleted)?,
            removed: add(self.removed, later.removed)?,
        })
    }
}

impl From<RemovedRows> for RowDiff {
    fn from(outcome: RemovedRows) -> Self {
        Self {
            deleted: outcome.deleted,
            removed: outcome.removed,
            ..Self::default()
        }
    }
}
