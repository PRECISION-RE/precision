use std::error::Error;

use super::EmissionError;

/// Original refusal of an admitted checkpointed emission.
#[derive(Debug, thiserror::Error)]
pub enum CheckedEmissionError<Admission: Error + 'static, Checkpoint: Error + 'static> {
    /// Original workspace admission refusal.
    #[error("canonical emission workspace refused")]
    Admission(#[source] Admission),
    /// Original refusal while preparing independently retained diagnostic backing.
    #[error("canonical diagnostic preparation refused")]
    DiagnosticPreparation(#[source] super::super::DiagnosticPreparationError<Admission>),
    /// Original refusal while preparing one independent source scratch grant.
    #[error("canonical source scratch preparation refused")]
    ScratchPreparation(#[source] super::super::ScratchReservationError<Admission>),
    /// Original caller checkpoint refusal.
    #[error("canonical emission checkpoint refused")]
    Checkpoint(#[source] Checkpoint),
    /// Original emission or sink refusal.
    #[error("canonical emission refused")]
    Emission(#[source] EmissionError),
    /// A prior scoped projection protocol refusal.
    #[error("canonical emission projection refused")]
    Projection(#[source] precision_wire_model::ProjectionError),
    /// A typed stop was claimed without returning its cause.
    #[error("canonical emission typed stop was not reported")]
    UnreportedTypedStop,
}
