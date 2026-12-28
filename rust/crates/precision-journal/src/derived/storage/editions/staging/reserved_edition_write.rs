use precision_resource_bounds::MemoryReservation;
use precision_resource_bounds::ResourceAdmission;

use crate::JournalError;
use crate::derived::accounting::{RowDiff, add};

/// Fixed write outcome retained under the caller's original account.
#[derive(Debug)]
pub(in crate::derived::storage::editions) struct ReservedEditionWrite<
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    /// Complete encoded length for an insertion, or no change to the original row.
    pub(super) inserted_length: Option<u64>,
    pub(super) _reservation: MemoryReservation<'memory, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized> ReservedEditionWrite<'_, '_, A> {
    /// Exact immutable-row accounting while the write receipt remains admitted.
    ///
    /// # Errors
    /// Checked byte overflow.
    pub(in crate::derived::storage::editions) fn row_diff(
        &self,
        key_bytes: usize,
    ) -> Result<RowDiff, JournalError> {
        let Some(length) = self.inserted_length else {
            return Ok(RowDiff::default());
        };
        Ok(RowDiff {
            written: 1,
            deleted: 0,
            added: add(key_bytes as u64, length).map_err(JournalError::from)?,
            removed: 0,
        })
    }
}
