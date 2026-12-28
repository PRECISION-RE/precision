use precision_project_format::{EmissionMode, EmissionSink};
use precision_wire_model::WireValue;
use std::ops::ControlFlow;

use super::super::super::emission::{CanonicalEmissionError, emit};
use crate::JournalError;

/// Exact persisted value form of an immutable source row.
pub(super) enum ImmutableValue<'value> {
    Record(&'value dyn WireValue),
    Identity(&'value dyn WireValue),
    Empty,
}

impl ImmutableValue<'_> {
    pub(super) fn emit(
        &self,
        sink: &mut dyn EmissionSink,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<()>, CanonicalEmissionError> {
        match self {
            Self::Record(value) => emit(*value, EmissionMode::Record, sink, checkpoint),
            Self::Identity(value) => emit(*value, EmissionMode::Identity, sink, checkpoint),
            Self::Empty => {
                if crate::derived::checked_checkpoint(checkpoint)
                    .map_err(CanonicalEmissionError::Checkpoint)?
                    .is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
                let accepted = sink.accept(&[]);
                if crate::derived::projection_entry()
                    .map_err(CanonicalEmissionError::Checkpoint)?
                    .is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
                accepted
                    .map(ControlFlow::Continue)
                    .map_err(CanonicalEmissionError::Emission)
            }
        }
    }
}
