use precision_resource_bounds::MemoryReservation;
use precision_resource_bounds::ResourceAdmission;
use precision_store::StoreWriter;

use super::{PreparedNamespace, StagedCommitError};
use crate::derived::accounting::RowDiff;

/// Fully checked source rows with their still-owned writer and prepared result grants.
pub(in crate::derived::storage::editions) struct StagedNamespace<
    'candidate,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
    W,
> {
    pub(super) writer: W,
    pub(super) prepared: PreparedNamespace<'candidate, 'memory, 'resources, A>,
    pub(super) writes: RowDiff,
    pub(super) _reservation: MemoryReservation<'memory, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized, W> std::fmt::Debug for StagedNamespace<'_, '_, '_, A, W> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StagedNamespace")
            .field("location", self.prepared.location())
            .field("writes", &self.writes)
            .finish_non_exhaustive()
    }
}

impl<'candidate, 'memory, 'resources, A: ResourceAdmission + ?Sized, W: StoreWriter>
    StagedNamespace<'candidate, 'memory, 'resources, A, W>
{
    /// Staged source bytes while the transaction and preparation remain owned here.
    pub(in crate::derived::storage::editions) fn writer(&self) -> &W {
        &self.writer
    }

    /// Checked raw row/key/value additions, excluding the caller's control and root writes.
    pub(in crate::derived::storage::editions) fn writes(&self) -> &RowDiff {
        &self.writes
    }

    /// Completes roles/accounting through the caller, retaining every prepared grant through commit.
    ///
    /// # Errors
    /// Exact completion callback refusal or actual store commit error, including uncertain durability.
    pub(in crate::derived::storage::editions) fn commit_with<T, E: std::error::Error + 'static>(
        mut self,
        complete: impl FnOnce(
            &mut W,
            &PreparedNamespace<'candidate, 'memory, 'resources, A>,
        ) -> Result<T, E>,
    ) -> Result<T, StagedCommitError<E>> {
        let completed =
            complete(&mut self.writer, &self.prepared).map_err(StagedCommitError::Completion)?;
        self.writer.commit().map_err(StagedCommitError::Commit)?;
        Ok(completed)
    }
}
