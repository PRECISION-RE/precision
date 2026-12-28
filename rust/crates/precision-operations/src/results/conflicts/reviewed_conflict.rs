use super::ConflictReviewState;
use precision_claims::ConflictAcknowledgement;
use precision_project_format::ConflictReviewRevision;

/// Immutable attributed review and its relation to current evidence.
#[derive(Debug, Clone, PartialEq, Eq, bon::Builder)]
pub struct ReviewedConflict {
    acknowledgement: ConflictAcknowledgement,
    revision: ConflictReviewRevision,
    state: ConflictReviewState,
}
impl ReviewedConflict {
    /// Original complete evidence, policy and reviewer attribution.
    #[must_use]
    pub const fn acknowledgement(&self) -> &ConflictAcknowledgement {
        &self.acknowledgement
    }
    /// Exact revision of the historical evidence.
    #[must_use]
    pub const fn revision(&self) -> ConflictReviewRevision {
        self.revision
    }
    /// Current matching evidence or superseded historical review.
    #[must_use]
    pub const fn state(&self) -> ConflictReviewState {
        self.state
    }
}
