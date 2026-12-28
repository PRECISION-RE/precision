use std::collections::BTreeMap;

use precision_resource_bounds::{ResourceBound, ResourceBounds};
use precision_version_control::ProjectTreeWalk;

use crate::constants::MIN_EVALUATED_MERGE_PARENTS;
use crate::merge::canonical_records;
use crate::{
    MergeError, MergeEvidence, MergeProvenance, MergeRecord, MergeRecordError, MergeSide,
    ProjectMergeEvidence,
};

/// Canonical supplied historical findings, grouped when the committed project equals a parent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectMergeFindings {
    records: Vec<MergeRecord>,
}

impl ProjectMergeFindings {
    /// Admits supplied leaf findings and complete tree walks for one original merge.
    /// Empty finding sets remain empty; matching scoped trees group nonempty findings into one manifest record.
    /// Path coverage and semantic evaluation belong to the upstream historical evaluator.
    ///
    /// # Errors
    /// Invalid provenance, incomplete walks, non-leaf evidence and canonical or resource refusals remain typed.
    pub fn new(
        parents: &[ProjectTreeWalk],
        committed: &ProjectTreeWalk,
        findings: Vec<MergeRecord>,
        provenance: &MergeProvenance,
        bounds: &ResourceBounds,
    ) -> Result<Self, MergeError> {
        if parents.len() < MIN_EVALUATED_MERGE_PARENTS {
            return Err(MergeRecordError::EvaluationParentCount {
                count: parents.len(),
            }
            .into());
        }
        if parents.len() != provenance.parents().len() {
            return Err(MergeRecordError::EvaluationProvenanceParentCount {
                expected: parents.len(),
                found: provenance.parents().len(),
            }
            .into());
        }
        for (index, parent) in parents.iter().enumerate() {
            if parent.completion().is_break() {
                return Err(MergeRecordError::ProjectEvaluationIncomplete {
                    side: MergeSide::Parent { index },
                }
                .into());
            }
        }
        if committed.completion().is_break() {
            return Err(MergeRecordError::ProjectEvaluationIncomplete {
                side: MergeSide::Committed,
            }
            .into());
        }
        for finding in &findings {
            finding.evidence().require_evaluation_leaf()?;
            if finding.provenance() != std::slice::from_ref(provenance) {
                return Err(MergeRecordError::ProjectEvaluationProvenance {
                    record: finding.identity().map_err(MergeRecordError::from)?,
                    expected: Box::new(provenance.clone()),
                    found: finding.provenance().to_vec(),
                }
                .into());
            }
        }
        let findings = canonical_records(findings)?;
        let records = if !findings.is_empty()
            && parents
                .iter()
                .any(|parent| parent.root() == committed.root())
        {
            vec![
                MergeRecord::builder()
                    .merge(MergeEvidence::ProjectEvaluation {
                        comparison: Box::new(
                            ProjectMergeEvidence::builder()
                                .parents(
                                    parents
                                        .iter()
                                        .map(|parent| parent.root().cloned())
                                        .collect(),
                                )
                                .maybe_committed(committed.root().cloned())
                                .subjects(
                                    findings
                                        .iter()
                                        .map(|record| record.evidence().clone())
                                        .collect(),
                                )
                                .build(),
                        ),
                    })
                    .provenance(vec![provenance.clone()])
                    .bounds(bounds)
                    .build()?,
            ]
        } else {
            findings
        };
        let mut counts = BTreeMap::<String, u64>::new();
        for record in &records {
            record.to_bytes_bounded(bounds)?;
            let count = counts.entry(record.evidence().path()).or_default();
            *count = ResourceBound::ProjectRecordCount
                .checked_total(bounds.limit(ResourceBound::ProjectRecordCount), *count, 1)
                .map_err(MergeRecordError::from)?;
        }
        Ok(Self { records })
    }

    /// Canonical output records, with grouped semantic details retained inside the manifest aggregate.
    #[must_use]
    pub fn records(&self) -> &[MergeRecord] {
        &self.records
    }
}
