use crate::{ClaimId, ConflictId};
use thiserror::Error;

/// Invalid retained arbitration conflict snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ConflictError {
    /// Declared identity differs from the fact, category, member and participants.
    #[error("retained conflict identity does not match its participants")]
    IdMismatch {
        /// Stored identifier.
        declared: ConflictId,
        /// Identity derived from stored semantic fields.
        derived: ConflictId,
    },
    /// Participants are duplicated or not in ascending identifier order.
    #[error("retained conflict participants are not strictly ordered")]
    ParticipantOrder,
    /// Effective support names a claim absent from the participants.
    #[error("chosen claim {claim} is absent from the conflict participants")]
    UnknownChosenClaim {
        /// Unsupported chosen identifier.
        claim: ClaimId,
    },
    /// Chosen support is duplicated or not in ascending identifier order.
    #[error("retained conflict chosen support is not strictly ordered")]
    ChosenOrder,
}
