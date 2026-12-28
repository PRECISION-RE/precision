use precision_resource_bounds::ResourceBounds;
use serde::{Deserialize, Serialize};

use super::merge_record_wire::MergeRecordWire;
use super::{MergeEvidence, MergeProvenance, MergeRecordError, MergeRecordId};
use crate::codec::{admit_record_size, canonical_set};
use crate::constants::MIN_EVALUATED_MERGE_PARENTS;
use crate::{RecordError, encode_record};

/// Canonical merge record with semantic identity independent of its provenance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "MergeRecordWire")]
pub struct MergeRecord {
    merge: MergeEvidence,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    provenance: Vec<MergeProvenance>,
}

#[bon::bon]
impl MergeRecord {
    /// Validated side-free evidence and canonical provenance set within the record budget.
    ///
    /// # Errors
    /// [`MergeRecordError`] for invalid evidence, canonical encoding or the configured bound.
    #[builder(finish_fn = build)]
    pub fn new(
        merge: MergeEvidence,
        #[builder(default)] provenance: Vec<MergeProvenance>,
        bounds: &ResourceBounds,
    ) -> Result<Self, MergeRecordError> {
        let record = Self::normalized(merge, provenance)?;
        record.to_bytes_bounded(bounds)?;
        Ok(record)
    }

    fn normalized(
        merge: MergeEvidence,
        provenance: Vec<MergeProvenance>,
    ) -> Result<Self, MergeRecordError> {
        let merge = merge.normalized()?;
        let provenance = canonical_set(provenance)?;
        if let Some(values) = merge.evaluation_parent_value_count() {
            if provenance.is_empty() {
                return Err(MergeRecordError::EvaluationProvenanceAbsent);
            }
            for origin in &provenance {
                if let MergeEvidence::NotEvaluable { failure, .. } = &merge
                    && let Some(expected) = failure.evaluated_revision()
                    && expected != origin.merge()
                {
                    return Err(MergeRecordError::NotEvaluableRevision {
                        expected: expected.clone(),
                        found: origin.merge().clone(),
                    });
                }
                if origin.parents().len() < MIN_EVALUATED_MERGE_PARENTS {
                    return Err(MergeRecordError::EvaluationParentCount {
                        count: origin.parents().len(),
                    });
                }
                if let MergeEvidence::NotEvaluable { failure, .. } = &merge {
                    failure.validate_original_parent_count(origin.parents().len())?;
                }
                if values > origin.parents().len() {
                    return Err(MergeRecordError::EvaluationParentValuesCount {
                        values,
                        parents: origin.parents().len(),
                    });
                }
            }
        }
        Ok(Self { merge, provenance })
    }

    /// Exact side-free conflict evidence.
    #[must_use]
    pub const fn evidence(&self) -> &MergeEvidence {
        &self.merge
    }

    /// Canonically ordered distinct original commit metadata.
    #[must_use]
    pub fn provenance(&self) -> &[MergeProvenance] {
        &self.provenance
    }

    /// Identity of evidence and canonical carrier path, excluding all provenance.
    ///
    /// # Errors
    /// [`RecordError`] when evidence cannot be canonically encoded.
    pub fn identity(&self) -> Result<MergeRecordId, RecordError> {
        MergeRecordId::of_evidence(&self.merge)
    }

    /// Canonical record bytes, without a file line terminator.
    ///
    /// # Errors
    /// [`MergeRecordError`] for encoding failure or an exceeded record budget.
    pub fn to_bytes_bounded(&self, bounds: &ResourceBounds) -> Result<Vec<u8>, MergeRecordError> {
        let bytes = encode_record(self)?;
        Self::admit_size(&bytes, bounds)?;
        Ok(bytes)
    }

    /// Read exact canonical bytes after admitting their size before decoding.
    ///
    /// # Errors
    /// [`MergeRecordError`] preserves evidence, canonical and bound refusals.
    pub fn parse(bytes: &[u8], bounds: &ResourceBounds) -> Result<Self, MergeRecordError> {
        Self::admit_size(bytes, bounds)?;
        let wire: MergeRecordWire =
            serde_json::from_slice(bytes).map_err(RecordError::Malformed)?;
        let record = Self::try_from(wire)?;
        if encode_record(&record)? != bytes {
            return Err(RecordError::NotCanonical.into());
        }
        Ok(record)
    }

    /// Union provenance for the same evidence, admitting the complete resulting record.
    ///
    /// # Errors
    /// [`MergeRecordError::EvidenceMismatch`] for distinct subjects or values; encoding and bound refusals.
    pub fn union_provenance(
        &self,
        other: &Self,
        bounds: &ResourceBounds,
    ) -> Result<Self, MergeRecordError> {
        let record = self.combine_provenance(other)?;
        record.to_bytes_bounded(bounds)?;
        Ok(record)
    }

    pub(crate) fn combine_provenance(&self, other: &Self) -> Result<Self, MergeRecordError> {
        if self.merge != other.merge {
            return Err(MergeRecordError::EvidenceMismatch {
                left: self.identity()?,
                right: other.identity()?,
            });
        }
        Self::normalized(
            self.merge.clone(),
            MergeProvenance::canonical_union(&self.provenance, &other.provenance)?,
        )
    }

    pub(crate) fn admit_size(
        bytes: &[u8],
        bounds: &ResourceBounds,
    ) -> Result<(), MergeRecordError> {
        admit_record_size(bytes, bounds)?;
        Ok(())
    }
}

impl TryFrom<MergeRecordWire> for MergeRecord {
    type Error = MergeRecordError;

    fn try_from(wire: MergeRecordWire) -> Result<Self, Self::Error> {
        Self::normalized(wire.merge, wire.provenance)
    }
}
