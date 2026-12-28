use precision_resource_bounds::{
    ResourceAdmission, ResourceBound, ResourceBoundError, ScopedMemory,
};

use super::resolution_admission_error::ResolutionAdmissionError;

/// Increments an entry count while preserving both arithmetic refusals.
pub(super) fn checked_increment<A, E>(
    value: usize,
    memory: &ScopedMemory<'_, A>,
) -> Result<usize, ResolutionAdmissionError<E>>
where
    A: ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    checked_add(value, 1, memory)
}

/// Adds entry counts while preserving both arithmetic refusals.
pub(super) fn checked_add<A, E>(
    value: usize,
    additional: usize,
    memory: &ScopedMemory<'_, A>,
) -> Result<usize, ResolutionAdmissionError<E>>
where
    A: ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    let incremented = (value as u64)
        .checked_add(additional as u64)
        .ok_or_else(|| {
            ResolutionAdmissionError::Stopped(E::from(memory.refuse(
                ResourceBoundError::AccountingOverflow {
                    bound: ResourceBound::EntryCount,
                    current: value as u64,
                    additional: additional as u64,
                },
            )))
        })?;
    usize::try_from(incremented).map_err(|_| {
        ResolutionAdmissionError::Stopped(E::from(memory.refuse(
            ResourceBoundError::RepresentationOverflow {
                bound: ResourceBound::EntryCount,
                value: incremented,
                maximum: usize::MAX as u64,
            },
        )))
    })
}
