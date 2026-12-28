use precision_claims::{ClaimId, FactKind};
use thiserror::Error;

/// Resolution choice does not identify suitable original examined participants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ConflictResolutionChoiceError {
    /// No original name is selected for alias retention.
    #[error("alias retention requires an examined name participant")]
    EmptyAliases,
    /// Selected identity is absent from the examined participant snapshot.
    #[error("claim {claim} is not an examined conflict participant")]
    UnknownParticipant {
        /// Identity selected by the caller.
        claim: ClaimId,
    },
    /// Selected participant is not a name assertion.
    #[error("claim {claim} asserts {kind:?}, not a name")]
    AliasRequiresName {
        /// Original selected participant.
        claim: ClaimId,
        /// Actual assertion family.
        kind: FactKind,
    },
}
