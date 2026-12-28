use precision_version_control::RevisionId;
use serde::{Deserialize, Serialize};

use crate::codec::canonical_set;
use crate::{MergeEvidence, MergeRecordError};

/// Proposed project-tree comparison retaining every distinct historical leaf finding.
#[derive(Debug, Clone, PartialEq, Eq, bon::Builder, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectMergeEvidence {
    parents: Vec<Option<RevisionId>>,
    committed: Option<RevisionId>,
    subjects: Vec<MergeEvidence>,
}

impl ProjectMergeEvidence {
    /// Distinct scoped parent roots, canonically ordered after record admission.
    #[must_use]
    pub fn parents(&self) -> &[Option<RevisionId>] {
        &self.parents
    }

    /// Scoped committed root, absent when the project directory was absent.
    #[must_use]
    pub const fn committed(&self) -> Option<&RevisionId> {
        self.committed.as_ref()
    }

    /// Complete distinct semantic evidence, without nested project aggregates.
    #[must_use]
    pub fn subjects(&self) -> &[MergeEvidence] {
        &self.subjects
    }

    pub(in crate::merge::record) fn parent_value_count(&self) -> usize {
        self.subjects
            .iter()
            .filter_map(MergeEvidence::evaluation_parent_value_count)
            .fold(self.parents.len(), usize::max)
    }

    pub(in crate::merge::record) fn normalized(self) -> Result<Self, MergeRecordError> {
        if self.parents.is_empty() {
            return Err(MergeRecordError::EvaluationParentsAbsent);
        }
        if !self.parents.contains(&self.committed) {
            return Err(MergeRecordError::ProjectEvaluationNoMatchingParent {
                committed: self.committed,
                parents: self.parents,
            });
        }
        if self.subjects.is_empty() {
            return Err(MergeRecordError::ProjectEvaluationSubjectsAbsent);
        }
        let subjects = self
            .subjects
            .into_iter()
            .map(|subject| {
                subject.require_evaluation_leaf()?;
                subject.normalized()
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            parents: canonical_set(self.parents)?,
            committed: self.committed,
            subjects: canonical_set(subjects)?,
        })
    }
}
