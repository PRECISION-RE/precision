use super::MergeEvaluationRecords;
use crate::{MergeRecordId, MergeSubjectDisposition, MergeValueEvidence};

/// Parsed value comparison with exact regenerated-identity admission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeValueEvaluation<T> {
    parents: Vec<T>,
    recomputed: T,
    committed: T,
    disposition: MergeSubjectDisposition,
    recomputed_record: Option<MergeRecordId>,
    has_recomputed_record: bool,
}

impl<T: Eq> MergeValueEvaluation<T> {
    pub(in crate::merge::evaluation) fn new(
        parents: Vec<T>,
        recomputed: T,
        committed: T,
        recomputed_record: Option<MergeRecordId>,
        records: &MergeEvaluationRecords<'_>,
    ) -> Self {
        let has_recomputed_record =
            recomputed_record.is_some_and(|identity| records.contains_committed(identity));
        let disposition = MergeSubjectDisposition::classify(
            &recomputed,
            &committed,
            &parents,
            recomputed_record.is_some(),
            has_recomputed_record,
        );
        Self {
            parents,
            recomputed,
            committed,
            disposition,
            recomputed_record,
            has_recomputed_record,
        }
    }
}

impl<T: Clone + Eq> MergeValueEvaluation<T> {
    pub(in crate::merge::evaluation) fn finding_evidence(&self) -> Option<MergeValueEvidence<T>> {
        if matches!(
            self.disposition,
            MergeSubjectDisposition::Clean | MergeSubjectDisposition::DeferredToRecord
        ) {
            return None;
        }
        Some(
            MergeValueEvidence::builder()
                .parents(self.parents.clone())
                .recomputed(self.recomputed.clone())
                .committed(self.committed.clone())
                .maybe_recomputed_record(self.recomputed_record)
                .has_recomputed_record(self.has_recomputed_record)
                .build(),
        )
    }
}

impl<T> MergeValueEvaluation<T> {
    /// Actual parent values in their supplied order.
    #[must_use]
    pub fn parents(&self) -> &[T] {
        &self.parents
    }
    /// Value produced by semantic recomputation.
    #[must_use]
    pub const fn recomputed(&self) -> &T {
        &self.recomputed
    }
    /// Value held by the historical merge commit.
    #[must_use]
    pub const fn committed(&self) -> &T {
        &self.committed
    }
    /// Parsed-value classification after exact record admission.
    #[must_use]
    pub const fn disposition(&self) -> MergeSubjectDisposition {
        self.disposition
    }
    /// Exact regenerated evidence identity, absent for a clean recomputation.
    #[must_use]
    pub const fn recomputed_record(&self) -> Option<MergeRecordId> {
        self.recomputed_record
    }
}
