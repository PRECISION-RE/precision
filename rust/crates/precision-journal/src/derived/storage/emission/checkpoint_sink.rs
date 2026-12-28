use precision_project_format::{EmissionError, EmissionMode, EmissionSink, emit_scoped};
use precision_wire_model::WireValue;
use std::ops::ControlFlow;

use super::canonical_emission_error::CanonicalEmissionError;
use crate::JournalError;

/// Sink and emission result admitted by each caller before emission.
pub(crate) const EMISSION_FRAME_BYTES: usize = size_of::<CheckpointSink<'static>>()
    + size_of::<Result<(), EmissionError>>()
    + size_of::<Option<std::time::Instant>>();

/// Canonical fragments checked against the caller's original stop source.
struct CheckpointSink<'call> {
    destination: &'call mut dyn EmissionSink,
    checkpoint: &'call mut dyn FnMut() -> Result<(), JournalError>,
    /// First stop of the checkpoint or of the projection, with its cause when it refused.
    stopped: Option<Result<(), JournalError>>,
}

impl CheckpointSink<'_> {
    /// Retains a stop and reports whether the emission ends.
    fn stops(&mut self, checked: Result<ControlFlow<()>, JournalError>) -> bool {
        self.stopped = match checked {
            Ok(ControlFlow::Continue(())) => return false,
            Ok(ControlFlow::Break(())) => Some(Ok(())),
            Err(cause) => Some(Err(cause)),
        };
        true
    }
}

impl EmissionSink for CheckpointSink<'_> {
    fn accept(&mut self, bytes: &[u8]) -> Result<(), EmissionError> {
        if self.stopped.is_some() {
            return Err(EmissionError::Sink);
        }
        let started = tracing::enabled!(tracing::Level::TRACE).then(std::time::Instant::now);
        let checked = crate::derived::checked_checkpoint(&mut self.checkpoint);
        if self.stops(checked) {
            return Err(EmissionError::Sink);
        }
        if let Some(started) = started {
            tracing::trace!(elapsed = ?started.elapsed(), "canonical emission checkpoint completed");
        }
        let accepted = self.destination.accept(bytes);
        if self.stops(crate::derived::projection_entry()) {
            return Err(EmissionError::Sink);
        }
        accepted
    }
}

/// Emits canonical bytes while retaining the first original checkpoint failure.
pub(crate) fn emit<V: WireValue + ?Sized>(
    value: &V,
    mode: EmissionMode,
    destination: &mut dyn EmissionSink,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<()>, CanonicalEmissionError> {
    if crate::derived::projection_entry()
        .map_err(CanonicalEmissionError::Checkpoint)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let mut sink = CheckpointSink {
        destination,
        checkpoint,
        stopped: None,
    };
    let emitted = emit_scoped(value, mode, &mut sink);
    match sink.stopped {
        Some(Ok(())) => Ok(ControlFlow::Break(())),
        Some(Err(cause)) => Err(CanonicalEmissionError::Checkpoint(cause)),
        None => {
            if crate::derived::projection_entry()
                .map_err(CanonicalEmissionError::Checkpoint)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            emitted
                .map(ControlFlow::Continue)
                .map_err(CanonicalEmissionError::Emission)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct UnreachedSink;

    impl EmissionSink for UnreachedSink {
        fn accept(&mut self, _: &[u8]) -> Result<(), EmissionError> {
            panic!("a stopped checkpoint must not reach the destination")
        }
    }

    #[test]
    fn checkpoint_typed_stop_precedes_a_later_checkpoint_error_and_sink() {
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            let emitted = emit(&true, EmissionMode::Record, &mut UnreachedSink, &mut || {
                assert_eq!(capture.capture(), Ok(true));
                Err(JournalError::ResourceAdmission(
                    precision_resource_bounds::ResourceBoundError::LimitReached {
                        bound: precision_resource_bounds::ResourceBound::PassTimeBudget,
                        limit: 1,
                        attempted: 2,
                    },
                ))
            })
            .unwrap();
            assert!(emitted.is_break());
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(matches!(
            outcome,
            Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
                if source.kind() == std::io::ErrorKind::Interrupted
        ));
    }
}
