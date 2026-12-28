use precision_project_format::{CountSink, EmissionMode};
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::WireValue;
use std::ops::ControlFlow;

use super::{CanonicalEmissionError, EMISSION_FRAME_BYTES, emit};
use crate::{DerivedError, JournalError};

/// Counts the exact canonical output under the original admission and checkpoint.
pub(in crate::derived) fn length(
    value: &dyn WireValue,
    mode: EmissionMode,
    memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), u64>, JournalError> {
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let frame = memory.reserve(
        (EMISSION_FRAME_BYTES + size_of::<CountSink>() + size_of::<ControlFlow<()>>()) as u64,
    );
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _frame = frame.map_err(Into::<DerivedError>::into)?;
    let mut count = CountSink::default();
    let emitted =
        emit(value, mode, &mut count, checkpoint).map_err(CanonicalEmissionError::into_journal)?;
    Ok(emitted.map_continue(|()| count.count()))
}
