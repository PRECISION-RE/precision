use precision_claims::{Conflict, ConflictResolutionAction, KindPolicy};

/// Expected current arbitration evidence and policy admitted inside the append transaction.
#[derive(Debug, Clone, PartialEq, Eq, bon::Builder)]
pub struct ConflictReviewRequest {
    conflict: Conflict,
    policy: KindPolicy,
    resolution: Option<ConflictResolutionAction>,
    analysis: Option<precision_claims::ExaminedAnalysis>,
}
impl ConflictReviewRequest {
    /// Actual examined current view and all qualified owner witnesses, absent for canonical-only evidence.
    #[must_use]
    pub const fn analysis(&self) -> Option<&precision_claims::ExaminedAnalysis> {
        self.analysis.as_ref()
    }
    /// Complete conflict snapshot the caller reviewed.
    #[must_use]
    pub const fn conflict(&self) -> &Conflict {
        &self.conflict
    }
    /// Applicable policy the caller reviewed.
    #[must_use]
    pub const fn policy(&self) -> &KindPolicy {
        &self.policy
    }
    /// Complete human action applied with the review, absent for attention-only acknowledgement.
    #[must_use]
    pub const fn resolution(&self) -> Option<&ConflictResolutionAction> {
        self.resolution.as_ref()
    }
}
