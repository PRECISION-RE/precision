use std::ops::ControlFlow;

use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};
use precision_store::StoreRead;

use super::fences::{FenceRecord, Fences, has_fence_rows, visit_fences};
use crate::derived::accounting::add;
use crate::derived::isolation_buffer::{grow_admitted_backing, grow_projection_checked};
use crate::derived::{checked_checkpoint, projection_entry};
use crate::{DerivedError, JournalError};

/// Holds the routed fence index and its backing capacity on the caller's original account.
pub(crate) struct ScopedFences<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    rows: Vec<FenceRecord>,
    record_bytes: u64,
    _reservation: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A> ScopedFences<'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    pub(crate) fn read(
        reader: &(impl StoreRead + ?Sized),
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), Self>, JournalError> {
        if checked_checkpoint(&mut || checkpoint())?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Self::read_after_checkpoint(reader, memory, &mut || {
            checked_checkpoint(&mut || checkpoint())
        })
    }

    /// Reads durable fence evidence before accounting enters a guarded family range.
    pub(in crate::derived::storage) fn read_existing(
        reader: &(impl StoreRead + ?Sized),
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<ControlFlow<()>, JournalError>,
    ) -> Result<ControlFlow<(), Option<Self>>, JournalError> {
        if checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if reader.has_stable_read_view() {
            let present = has_fence_rows(reader);
            if projection_entry()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            if !present? {
                return Ok(ControlFlow::Continue(None));
            }
        }
        Ok(Self::read_after_checkpoint(reader, memory, checkpoint)?
            .map_continue(|index| (!index.rows.is_empty()).then_some(index)))
    }

    fn read_after_checkpoint(
        reader: &(impl StoreRead + ?Sized),
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<ControlFlow<()>, JournalError>,
    ) -> Result<ControlFlow<(), Self>, JournalError> {
        let frame = memory.reserve(size_of::<Self>() as u64);
        if projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let mut reservation = frame.map_err(Into::<DerivedError>::into)?;
        let decoding_bytes = size_of::<FenceRecord>() as u64;
        if grow_projection_checked(&mut reservation, decoding_bytes)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let mut rows = Vec::new();
        let mut record_bytes = 0;
        let visited = visit_fences(reader, checkpoint, |record, bytes| {
            record_bytes = add(record_bytes, bytes)?;
            if grow_admitted_backing(&mut rows, &mut reservation)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            rows.push(record);
            Ok(ControlFlow::Continue(()))
        })?;
        if visited.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let released = reservation.shrink(decoding_bytes);
        debug_assert!(released);
        Ok(ControlFlow::Continue(Self {
            rows,
            record_bytes,
            _reservation: reservation,
        }))
    }

    /// Holds admitted records for the consumer and borrows the empty index on a stable view.
    pub(crate) fn with_read_in<T>(
        reader: &(impl StoreRead + ?Sized),
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
        consume: impl FnOnce(&Fences<&[FenceRecord]>) -> Result<ControlFlow<(), T>, JournalError>,
    ) -> Result<ControlFlow<(), T>, JournalError> {
        static EMPTY: Fences<&[FenceRecord]> = Fences::from_rows(&[], 0);
        let ControlFlow::Continue(index) = Self::read_existing(reader, memory, &mut || {
            checked_checkpoint(&mut || checkpoint())
        })?
        else {
            return Ok(ControlFlow::Break(()));
        };
        match &index {
            Some(index) => consume(&index.view()),
            None => consume(&EMPTY),
        }
    }

    /// Borrows the ordered records while the caller's admission stays live.
    pub(crate) fn view(&self) -> Fences<&[FenceRecord]> {
        Fences::from_rows(self.rows.as_slice(), self.record_bytes)
    }
}

#[cfg(test)]
mod tests;
