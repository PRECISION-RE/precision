use thiserror::Error;

/// Refusal of final adoption for detached memory ownership.
#[derive(Debug, Error)]
pub enum DetachedMemoryAdoptionError<Admission: std::error::Error + 'static> {
    /// The supplied workspace did not issue this ownership.
    #[error("detached memory belongs to a different workspace")]
    WorkspaceMismatch,
    /// The original admission refused final adoption.
    #[error("original admission refused detached memory adoption")]
    Admission(#[source] Admission),
}
