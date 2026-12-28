use precision_resource_bounds::{ResourceBound, ResourceBounds};

use crate::merge::canonical_records;
use crate::{MergeError, MergeEvidence, MergeProvenance, MergeRecord, MergeRecordError};

pub(in crate::merge::evaluation) fn evaluated_records(
    evidence: impl IntoIterator<Item = (MergeEvidence, usize)>,
    provenance: &MergeProvenance,
    bounds: &ResourceBounds,
) -> Result<Vec<MergeRecord>, MergeError> {
    let records = evidence
        .into_iter()
        .map(|(merge, parent_count)| {
            if provenance.parents().len() != parent_count {
                return Err(MergeRecordError::EvaluationProvenanceParentCount {
                    expected: parent_count,
                    found: provenance.parents().len(),
                });
            }
            MergeRecord::builder()
                .merge(merge)
                .provenance(vec![provenance.clone()])
                .bounds(bounds)
                .build()
        })
        .collect::<Result<Vec<_>, _>>()?;
    let records = canonical_records(records)?;
    bounds
        .check(
            ResourceBound::ProjectRecordCount,
            u64::try_from(records.len()).unwrap_or(u64::MAX),
        )
        .map_err(MergeRecordError::from)?;
    Ok(records)
}
