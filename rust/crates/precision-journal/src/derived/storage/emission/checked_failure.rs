use precision_project_format::{CheckedEmissionError, EmissionError};
use precision_resource_bounds::ResourceAdmission;

use crate::{DerivedError, JournalError};

/// Retains the original checked emission authority and failure.
pub(crate) fn checked_emission_failure<A>(
    source: CheckedEmissionError<A::Error, JournalError>,
) -> JournalError
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    checked_emission_failure_with::<A, _>(source, std::convert::identity)
}

pub(in crate::derived::storage) fn checked_emission_failure_with<A, C>(
    source: CheckedEmissionError<A::Error, C>,
    checkpoint: impl FnOnce(C) -> JournalError,
) -> JournalError
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    C: std::error::Error + 'static,
{
    match source {
        CheckedEmissionError::Admission(source) => Into::<DerivedError>::into(source).into(),
        CheckedEmissionError::DiagnosticPreparation(source) => {
            // TODO: Prepare this retained refusal under its original diagnostic owner.
            crate::derived::storage::stored_row::source_inspection_failure(
                precision_wire_model::SourceFailureClass::Operational,
                source,
            )
            .into()
        }
        CheckedEmissionError::ScratchPreparation(source) => {
            // TODO: Prepare this retained refusal under its original diagnostic owner.
            crate::derived::storage::stored_row::source_inspection_failure(
                precision_wire_model::SourceFailureClass::Operational,
                source,
            )
            .into()
        }
        CheckedEmissionError::Checkpoint(source) => checkpoint(source),
        CheckedEmissionError::Projection(source)
        | CheckedEmissionError::Emission(EmissionError::Projection(source)) => {
            DerivedError::from(source).into()
        }
        CheckedEmissionError::Emission(source) => JournalError::Emission(source),
        CheckedEmissionError::UnreportedTypedStop => DerivedError::UnreportedEmissionStop.into(),
    }
}
