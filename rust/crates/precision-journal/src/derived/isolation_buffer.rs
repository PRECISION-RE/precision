use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_resource_bounds::{
    MemoryDetachError, MemoryReservation, ResourceAdmission, ScopedMemory,
};

use super::IsolationItems;
use crate::{DerivedError, JournalError};

pub(crate) struct IsolationBuffer<'workspace, 'resources, A: ResourceAdmission + ?Sized, Entry> {
    pub(crate) entries: Vec<Entry>,
    capacity: Option<MemoryReservation<'workspace, 'resources, A>>,
    memory: &'workspace ScopedMemory<'resources, A>,
}

impl<'workspace, 'resources, A, Entry> IsolationBuffer<'workspace, 'resources, A, Entry>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    pub(crate) fn new(memory: &'workspace ScopedMemory<'resources, A>) -> Self {
        Self {
            entries: Vec::new(),
            capacity: None,
            memory,
        }
    }

    pub(crate) fn reserve(&mut self, required: usize) -> Result<(), JournalError> {
        match self.reserve_after(required, || Ok(ControlFlow::<Infallible>::Continue(())))? {
            ControlFlow::Continue(()) => Ok(()),
            ControlFlow::Break(never) => match never {},
        }
    }

    fn reserve_after<Stopped>(
        &mut self,
        required: usize,
        after_admission: impl FnOnce() -> Result<ControlFlow<Stopped>, JournalError>,
    ) -> Result<ControlFlow<Stopped>, JournalError> {
        if required <= self.entries.capacity() {
            return Ok(ControlFlow::Continue(()));
        }
        let bytes = capacity_bytes::<Entry>(required)?;
        let capacity = self.memory.reserve(bytes);
        let checked = after_admission()?;
        if checked.is_break() {
            return Ok(checked);
        }
        let capacity = capacity.map_err(Into::<DerivedError>::into)?;
        replace_admitted_backing(&mut self.entries, required)?;
        let old_capacity = self.capacity.replace(capacity);
        drop(old_capacity);
        Ok(ControlFlow::Continue(()))
    }

    fn next_capacity(&self) -> Result<usize, JournalError> {
        if self.entries.len() == self.entries.capacity() {
            let current = self.entries.capacity().max(1);
            return current
                .checked_mul(2)
                .ok_or(JournalError::IsolationDiagnosticLayout);
        }
        Ok(self.entries.capacity())
    }

    pub(crate) fn reserve_next(&mut self) -> Result<(), JournalError> {
        self.reserve(self.next_capacity()?)
    }

    /// Preserves a typed projection stop captured by the admission before touching the allocator.
    pub(crate) fn reserve_next_checked(&mut self) -> Result<ControlFlow<()>, JournalError> {
        self.reserve_checked(self.next_capacity()?)
    }

    pub(crate) fn reserve_checked(
        &mut self,
        required: usize,
    ) -> Result<ControlFlow<()>, JournalError> {
        self.reserve_after(required, crate::derived::projection_entry)
    }

    pub(crate) fn push(&mut self, entry: Entry) -> Result<(), JournalError> {
        self.reserve_next()?;
        self.entries.push(entry);
        Ok(())
    }

    pub(crate) fn push_checked(&mut self, entry: Entry) -> Result<ControlFlow<()>, JournalError> {
        Ok(self
            .reserve_next_checked()?
            .map_continue(|()| self.entries.push(entry)))
    }

    pub(crate) fn into_owned(self) -> Result<IsolationItems<Entry>, JournalError> {
        self.into_owned_with(JournalError::IsolationHistoryDetach)
    }

    pub(crate) fn into_owned_with(
        mut self,
        refusal: impl FnOnce(MemoryDetachError<DerivedError>) -> JournalError,
    ) -> Result<IsolationItems<Entry>, JournalError> {
        let custody = self
            .capacity
            .as_mut()
            .map(|capacity| {
                capacity
                    .detach()
                    .map_err(|source| refusal(source.map_admission(Into::into)))
            })
            .transpose()?;
        Ok(IsolationItems {
            entries: self.entries,
            custody,
        })
    }
}

pub(super) fn capacity_bytes<Entry>(capacity: usize) -> Result<u64, JournalError> {
    std::alloc::Layout::array::<Entry>(capacity)
        .ok()
        .and_then(|layout| u64::try_from(layout.size()).ok())
        .ok_or(JournalError::IsolationDiagnosticLayout)
}

/// Grows the existing vector after its caller admits both possible backings.
pub(super) fn replace_admitted_backing<Entry>(
    entries: &mut Vec<Entry>,
    capacity: usize,
) -> Result<(), JournalError> {
    // Reallocation can move the backing, but there is only one live Vec header.
    entries
        .try_reserve_exact(capacity - entries.len())
        .map_err(JournalError::IsolationDiagnosticAllocation)?;
    debug_assert_eq!(entries.capacity(), capacity);
    Ok(())
}

/// Grows a vector on the original result grant and retires its actual old backing.
pub(super) fn grow_admitted_backing<A, Entry>(
    entries: &mut Vec<Entry>,
    reservation: &mut MemoryReservation<'_, '_, A>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let capacity = entries.capacity();
    if entries.len() < capacity {
        return Ok(ControlFlow::Continue(()));
    }
    let target = capacity
        .max(1)
        .checked_mul(2)
        .ok_or(JournalError::IsolationDiagnosticLayout)?;
    let old = capacity_bytes::<Entry>(capacity)?;
    let new = capacity_bytes::<Entry>(target)?;
    if grow_projection_checked(reservation, new)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let replaced = replace_admitted_backing(entries, target);
    let released = reservation.shrink(if replaced.is_ok() { old } else { new });
    debug_assert!(released);
    replaced?;
    Ok(ControlFlow::Continue(()))
}

/// Extends a live grant, rolling back if the original projection stops during admission.
pub(super) fn grow_projection_checked<A>(
    reservation: &mut MemoryReservation<'_, '_, A>,
    bytes: u64,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let admitted = reservation.grow(bytes);
    let projection = crate::derived::projection_entry();
    if !matches!(&projection, Ok(ControlFlow::Continue(()))) {
        if admitted.is_ok() {
            let released = reservation.shrink(bytes);
            debug_assert!(released);
        }
        return projection;
    }
    admitted.map_err(Into::<DerivedError>::into)?;
    projection
}
