use thiserror::Error;

/// Refusal to prepare final retention for a diagnostic.
#[derive(Debug, Error)]
pub enum DiagnosticRetentionError<Admission: std::error::Error + 'static> {
    /// An exact reservation was issued by another workspace.
    #[error("diagnostic reservation belongs to a different workspace")]
    WorkspaceMismatch,
    /// The provider returned a capability for a different request.
    #[error("diagnostic retention authority belongs to a different preparation")]
    AuthorityMismatch,
    /// The provider returned success without continuing the original request.
    #[error("diagnostic retention preparation returned no authority")]
    Unreported,
    /// The provider intercepted an unwind from the authorized receiver.
    #[error("diagnostic retention receiver did not complete")]
    Aborted,
    /// Original diagnostic preparation refusal.
    #[error("original admission refused diagnostic retention")]
    Admission(#[source] Admission),
    /// The destination for the exact pending owner set has no representable extent.
    #[error("diagnostic retention destination layout cannot be represented")]
    DestinationLayout,
    /// The original account could not transfer its destination reservation.
    #[error("diagnostic retention destination ownership could not be transferred")]
    DestinationDetach(#[source] super::MemoryDetachError<Admission>),
    /// The original allocator could not create the admitted destination.
    #[error("diagnostic retention destination allocation failed")]
    DestinationAllocation(#[source] std::collections::TryReserveError),
}

impl<Admission: std::error::Error + 'static> DiagnosticRetentionError<Admission> {
    /// Changes the original admission carrier and preserves all retention failure categories.
    pub fn map_admission<Mapped: std::error::Error + 'static>(
        self,
        map: impl FnOnce(Admission) -> Mapped,
    ) -> DiagnosticRetentionError<Mapped> {
        match self {
            Self::WorkspaceMismatch => DiagnosticRetentionError::WorkspaceMismatch,
            Self::AuthorityMismatch => DiagnosticRetentionError::AuthorityMismatch,
            Self::Unreported => DiagnosticRetentionError::Unreported,
            Self::Aborted => DiagnosticRetentionError::Aborted,
            Self::Admission(source) => DiagnosticRetentionError::Admission(map(source)),
            Self::DestinationLayout => DiagnosticRetentionError::DestinationLayout,
            Self::DestinationDetach(source) => {
                DiagnosticRetentionError::DestinationDetach(source.map_admission(map))
            }
            Self::DestinationAllocation(source) => {
                DiagnosticRetentionError::DestinationAllocation(source)
            }
        }
    }
}
