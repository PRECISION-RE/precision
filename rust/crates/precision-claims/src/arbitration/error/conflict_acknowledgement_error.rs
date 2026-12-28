use crate::{ClaimId, ConflictError, ConflictResolutionError, PolicyError};
use thiserror::Error;

/// Incomplete or inconsistent immutable conflict review evidence.
#[derive(Debug, Error)]
pub enum ConflictAcknowledgementError {
    /// Original qualified evidence is structurally inconsistent.
    #[error("acknowledged examined analysis is inconsistent")]
    Analysis(#[from] crate::ExaminedAnalysisError),
    /// Applied human action is inconsistent with the complete examined evidence.
    #[error("conflict resolution action is inconsistent")]
    Resolution(#[from] ConflictResolutionError),
    /// Conflict identity or chosen support is inconsistent.
    #[error("acknowledged conflict snapshot is inconsistent")]
    Conflict(#[from] ConflictError),
    /// Retained policy cannot combine the conflict's fact kind.
    #[error("acknowledged conflict policy is incompatible")]
    Policy(#[from] PolicyError),
    /// Snapshot claims do not exactly cover the conflict's ordered participants.
    #[error("acknowledgement claims do not match the conflict participants")]
    ParticipantMismatch {
        /// Exact participant identities required by the conflict snapshot.
        expected: Vec<ClaimId>,
        /// Claim identities supplied in their offered order.
        found: Vec<ClaimId>,
    },
    /// Snapshot includes a participant already retracted before the review.
    #[error("acknowledgement participant {claim} is retracted")]
    RetractedParticipant {
        /// Inactive retained assertion.
        claim: ClaimId,
    },
}
