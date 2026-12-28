use std::alloc::Layout;
use std::sync::atomic::AtomicUsize;

use bytes::Bytes;
use precision_pass_host::PassContext;
use precision_resource_bounds::LiveMemoryReservation;

use super::TerminalStorageError;

pub(super) fn reserve(
    context: &PassContext,
    bytes: u64,
) -> Result<LiveMemoryReservation, TerminalStorageError> {
    let mut storage = None;
    context.admit_composite_live_memory(context.resources(), None, &mut storage, bytes)?;
    storage.ok_or(TerminalStorageError::MissingRegistration)
}

pub(super) fn requested(bytes: usize) -> Result<u64, TerminalStorageError> {
    u64::try_from(bytes).map_err(|_| TerminalStorageError::Layout)
}

pub(super) fn buffer(
    output: &mut LiveMemoryReservation,
    length: usize,
    fill: impl FnOnce(&mut [u8]) -> Result<(), TerminalStorageError>,
) -> Result<Bytes, TerminalStorageError> {
    if length == 0 {
        return Ok(Bytes::new());
    }
    // bytes 1.12.1 puts the moved Vec and a reference count in its repr(C) Owned<T>.
    let (owner, _) = Layout::new::<AtomicUsize>()
        .extend(Layout::new::<Vec<u8>>())
        .map_err(|_| TerminalStorageError::Layout)?;
    let bytes = length
        .checked_add(owner.pad_to_align().size())
        .ok_or(TerminalStorageError::Layout)?;
    output.grow(requested(bytes)?)?;
    let mut backing = Vec::new();
    backing.try_reserve_exact(length)?;
    backing.resize(length, 0);
    fill(&mut backing)?;
    Ok(Bytes::from_owner(backing))
}

pub(super) fn terminal_json(
    output: &mut LiveMemoryReservation,
    error: &impl serde::Serialize,
    bytes: usize,
) -> Result<Bytes, TerminalStorageError> {
    buffer(output, bytes, |mut destination| {
        serde_json::to_writer(&mut destination, error)?;
        if !destination.is_empty() {
            return Err(TerminalStorageError::LengthChanged {
                remaining: destination.len(),
            });
        }
        Ok(())
    })
}
