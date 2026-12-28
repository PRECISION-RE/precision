use serde::{Deserialize, Serialize};

use crate::codec::canonical_set;
use crate::{MergeRecordError, MergeRecordId, MergeSubjectDisposition};

/// Proposed parsed comparison facts, validated when admitted as a canonical merge record.
#[derive(Debug, Clone, PartialEq, Eq, bon::Builder, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MergeValueEvidence<T> {
    parents: Vec<T>,
    recomputed: T,
    committed: T,
    #[serde(skip_serializing_if = "Option::is_none")]
    recomputed_record: Option<MergeRecordId>,
    #[builder(default)]
    has_recomputed_record: bool,
}

impl<T: Eq> MergeValueEvidence<T> {
    /// Classification derived from the stored parsed values and exact-record admission facts.
    #[must_use]
    pub fn disposition(&self) -> MergeSubjectDisposition {
        MergeSubjectDisposition::classify(
            &self.recomputed,
            &self.committed,
            &self.parents,
            self.recomputed_record.is_some(),
            self.has_recomputed_record,
        )
    }
}

impl<T: Eq + Serialize> MergeValueEvidence<T> {
    pub(in crate::merge::record) fn normalized(self) -> Result<Self, MergeRecordError> {
        if self.parents.is_empty() {
            return Err(MergeRecordError::EvaluationParentsAbsent);
        }
        if self.has_recomputed_record && self.recomputed_record.is_none() {
            return Err(MergeRecordError::EvaluationRecordWithoutContest);
        }
        let evidence = Self {
            parents: canonical_set(self.parents)?,
            ..self
        };
        let disposition = evidence.disposition();
        if matches!(
            disposition,
            MergeSubjectDisposition::Clean | MergeSubjectDisposition::DeferredToRecord
        ) {
            return Err(MergeRecordError::EvaluationNotFinding { disposition });
        }
        Ok(evidence)
    }
}

impl<T> MergeValueEvidence<T> {
    /// Distinct actual-parent values, canonically ordered after record admission.
    #[must_use]
    pub fn parents(&self) -> &[T] {
        &self.parents
    }

    /// Value produced by the original evaluator version.
    #[must_use]
    pub const fn recomputed(&self) -> &T {
        &self.recomputed
    }

    /// Effective value in the historical merge commit.
    #[must_use]
    pub const fn committed(&self) -> &T {
        &self.committed
    }

    /// Exact regenerated driver evidence identity, absent for a clean recomputation.
    #[must_use]
    pub const fn recomputed_record(&self) -> Option<MergeRecordId> {
        self.recomputed_record
    }

    /// Whether the historical committed file held the exact regenerated driver evidence.
    #[must_use]
    pub const fn has_recomputed_record(&self) -> bool {
        self.has_recomputed_record
    }

    /// Recorded parent, recomputed and committed values without inferring a current merge result.
    pub(crate) fn values(&self) -> impl Iterator<Item = &T> {
        self.parents
            .iter()
            .chain([&self.recomputed, &self.committed])
    }
}
