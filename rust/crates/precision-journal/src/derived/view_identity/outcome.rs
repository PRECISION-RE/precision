use std::ops::ControlFlow;

use precision_binary_model::SHA256_HEX_CHARS;
use precision_claims::NamespaceId;
use precision_decimal_integer::{MAX_SAFE_JSON_INTEGER, with_decimal_text};
use precision_project_format::{EmissionError, HashSink};
use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};

use crate::{DerivedError, JournalError, UnverifiedFigure, UnverifiedOperation};

// Only one scalar formatter is active at a time.
const DECIMAL_TEXT_BYTES: usize = i128::MAX.ilog10() as usize + 2;
const SCALAR_WORKSPACE_BYTES: usize = if DECIMAL_TEXT_BYTES > SHA256_HEX_CHARS {
    DECIMAL_TEXT_BYTES
} else {
    SHA256_HEX_CHARS
};

pub(super) fn emit<A>(
    namespace: &NamespaceId,
    operation: UnverifiedOperation,
    limit: u64,
    figure: UnverifiedFigure,
    hash: &mut HashSink,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if crate::derived::checked_checkpoint(&mut || checkpoint())?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let bytes = (SCALAR_WORKSPACE_BYTES
        + size_of::<(&NamespaceId, UnverifiedOperation, u64, UnverifiedFigure)>()
        // Each formatter lends one slice. Its borrow ends when the hash consumes it.
        + size_of::<(&mut HashSink, &[u8])>()
        + size_of::<MemoryReservation<'_, '_, A>>()) as u64;
    let frame = memory.reserve(bytes);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _frame = frame.map_err(Into::<DerivedError>::into)?;
    if verify_numbers(limit, figure, checkpoint)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    write_outcome(namespace, operation, limit, figure, hash);
    crate::derived::checked_checkpoint(&mut || checkpoint())
}

pub(super) fn verify_numbers(
    limit: u64,
    figure: UnverifiedFigure,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<()>, JournalError> {
    for value in [figure.bytes(), limit] {
        if crate::derived::checked_checkpoint(&mut || checkpoint())?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if i128::from(value) > MAX_SAFE_JSON_INTEGER {
            return Err(JournalError::Emission(EmissionError::UnsafeInteger {
                negative: false,
                magnitude: value,
            }));
        }
    }
    Ok(ControlFlow::Continue(()))
}

/// Emits a checked stored scope after the source census has released its scratch.
pub(crate) fn emit_retained<A>(
    namespace: &NamespaceId,
    operation: UnverifiedOperation,
    limit: u64,
    figure: UnverifiedFigure,
    hash: &mut HashSink,
    frame: &mut MemoryReservation<'_, '_, A>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let bytes = (SCALAR_WORKSPACE_BYTES
        + size_of::<(&NamespaceId, UnverifiedOperation, u64, UnverifiedFigure)>()
        + size_of::<(&mut HashSink, &mut MemoryReservation<'_, '_, A>)>()) as u64;
    if crate::derived::isolation_buffer::grow_projection_checked(frame, bytes)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    write_outcome(namespace, operation, limit, figure, hash);
    let released = frame.shrink(bytes);
    debug_assert!(released);
    Ok(ControlFlow::Continue(()))
}

fn write_outcome(
    namespace: &NamespaceId,
    operation: UnverifiedOperation,
    limit: u64,
    value: UnverifiedFigure,
    hash: &mut HashSink,
) {
    hash.update(match value {
        UnverifiedFigure::Exact(_) => b"{\"figure\":{\"Exact\":".as_slice(),
        UnverifiedFigure::LowerBound(_) => b"{\"figure\":{\"LowerBound\":".as_slice(),
    });
    with_decimal_text(value.bytes(), |text| hash.update(text.as_bytes()));
    hash.update(b"},\"limit\":");
    with_decimal_text(limit, |text| hash.update(text.as_bytes()));
    hash.update(b",\"namespace\":\"");
    namespace
        .identity_ref()
        .with_hexadecimal_text(|text| hash.update(text.as_bytes()));
    hash.update(match operation {
        UnverifiedOperation::HeaderValidation => {
            b"\",\"operation\":\"HeaderValidation\"}".as_slice()
        }
        UnverifiedOperation::AttestationRow => b"\",\"operation\":\"AttestationRow\"}".as_slice(),
        UnverifiedOperation::RowValidation => b"\",\"operation\":\"RowValidation\"}".as_slice(),
    });
}

#[cfg(test)]
mod tests {
    use precision_binary_model::InputIdentity;
    use precision_claims::NamespaceId;
    use precision_project_format::encode_identity;
    use precision_resource_bounds::ResourceBounds;

    use super::*;
    use crate::NamespaceUnverified;

    #[test]
    fn fixed_outcomes_match_the_shared_identity_encoding() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        for operation in [
            UnverifiedOperation::HeaderValidation,
            UnverifiedOperation::AttestationRow,
            UnverifiedOperation::RowValidation,
        ] {
            for figure in [
                UnverifiedFigure::Exact(0),
                UnverifiedFigure::LowerBound(u64::try_from(MAX_SAFE_JSON_INTEGER).unwrap()),
            ] {
                let outcome = NamespaceUnverified {
                    namespace: NamespaceId::new(InputIdentity::of_content(b"bounded outcome")),
                    operation,
                    limit: 4096,
                    figure,
                };
                let expected = InputIdentity::of_content(&encode_identity(&outcome).unwrap());
                let mut hash = HashSink::new();
                assert!(
                    emit(
                        &outcome.namespace,
                        outcome.operation,
                        outcome.limit,
                        outcome.figure,
                        &mut hash,
                        &memory,
                        &|| Ok(())
                    )
                    .unwrap()
                    .is_continue()
                );
                assert_eq!(hash.finish(), expected);
                assert_eq!(memory.retained_bytes(), 0);
            }
        }
    }

    #[test]
    fn the_original_checkpoint_precedes_each_numeric_refusal() {
        use precision_resource_bounds::{ResourceBound, ResourceBoundError};
        use std::cell::Cell;

        for (figure, limit, stop) in [
            (UnverifiedFigure::Exact(u64::MAX), 4096, 2),
            (UnverifiedFigure::Exact(4096), u64::MAX, 3),
        ] {
            let bounds = ResourceBounds::default();
            let memory = ScopedMemory::new(&bounds);
            let sibling = memory.reserve(32).unwrap();
            let calls = Cell::new(0);
            let row = NamespaceUnverified {
                namespace: NamespaceId::new(InputIdentity::of_content(b"stopped outcome")),
                operation: UnverifiedOperation::RowValidation,
                limit,
                figure,
            };
            let stopped = emit(
                &row.namespace,
                row.operation,
                row.limit,
                row.figure,
                &mut HashSink::new(),
                &memory,
                &|| {
                    calls.set(calls.get() + 1);
                    if calls.get() == stop {
                        return Err(JournalError::ResourceAdmission(
                            ResourceBoundError::LimitReached {
                                bound: ResourceBound::PassTimeBudget,
                                limit: 7,
                                attempted: 8,
                            },
                        ));
                    }
                    Ok(())
                },
            );
            assert!(matches!(
                stopped,
                Err(JournalError::ResourceAdmission(
                    ResourceBoundError::LimitReached {
                        bound: ResourceBound::PassTimeBudget,
                        limit: 7,
                        attempted: 8,
                    }
                ))
            ));
            assert_eq!(calls.get(), stop);
            assert_eq!(memory.retained_bytes(), 32);
            drop(sibling);
            assert_eq!(memory.retained_bytes(), 0);
        }
    }
}
