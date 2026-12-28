use precision_claims::ClaimId;

use crate::merge::evaluation::comparison::{MergeEvaluationRecords, MergeValueEvaluation};
use crate::{ClaimState, MergeRecordId, MergeSubjectDisposition, MergeValueEvidence};

/// Parsed state comparison and exact record deferral for one immutable claim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimMergeEvaluation {
    claim: ClaimId,
    base: ClaimState,
    comparison: MergeValueEvaluation<ClaimState>,
}

impl ClaimMergeEvaluation {
    pub(super) fn finding_evidence(&self) -> Option<MergeValueEvidence<ClaimState>> {
        self.comparison.finding_evidence()
    }

    pub(super) fn new(
        claim: ClaimId,
        base: ClaimState,
        parents: Vec<ClaimState>,
        recomputed: ClaimState,
        committed: ClaimState,
        recomputed_record: Option<MergeRecordId>,
        records: &MergeEvaluationRecords<'_>,
    ) -> Self {
        Self {
            claim,
            base,
            comparison: MergeValueEvaluation::new(
                parents,
                recomputed,
                committed,
                recomputed_record,
                records,
            ),
        }
    }

    /// Immutable claim being compared.
    #[must_use]
    pub const fn claim(&self) -> ClaimId {
        self.claim
    }

    /// State in the common ancestor, absent without an ancestor claim.
    #[must_use]
    pub const fn base(&self) -> ClaimState {
        self.base
    }

    /// Actual parent states in the supplied parent order.
    #[must_use]
    pub fn parents(&self) -> &[ClaimState] {
        self.comparison.parents()
    }

    /// State produced by the common semantic entity merge.
    #[must_use]
    pub const fn recomputed(&self) -> ClaimState {
        *self.comparison.recomputed()
    }

    /// Effective state in the historical merge commit.
    #[must_use]
    pub const fn committed(&self) -> ClaimState {
        *self.comparison.committed()
    }

    /// Parsed-value classification with exact per-claim record deferral.
    #[must_use]
    pub const fn disposition(&self) -> MergeSubjectDisposition {
        self.comparison.disposition()
    }

    /// Exact regenerated record, absent for a clean recomputation.
    #[must_use]
    pub const fn recomputed_record(&self) -> Option<MergeRecordId> {
        self.comparison.recomputed_record()
    }
}
