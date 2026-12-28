use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use serde::{Deserialize, Serialize};

use super::ManifestMergeRecordsError;
use crate::MergeRecord;
use crate::merge::canonical_records;

/// Identity-ordered manifest evidence with coalesced provenance.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<MergeRecord>")]
pub struct ManifestMergeRecords(Vec<MergeRecord>);

impl ManifestMergeRecords {
    /// Canonical evidence set belonging to manifest members.
    ///
    /// # Errors
    /// Foreign entity subjects and canonical evidence failures remain typed.
    pub fn new(records: Vec<MergeRecord>) -> Result<Self, ManifestMergeRecordsError> {
        let records = canonical_records(records)?;
        for record in &records {
            if let Some(element) = record.evidence().element() {
                return Err(ManifestMergeRecordsError::EntitySubject {
                    record: record.identity().map_err(crate::MergeRecordError::from)?,
                    element,
                });
            }
        }
        Ok(Self(records))
    }

    /// Complete records in strictly ascending semantic identity order.
    #[must_use]
    pub fn records(&self) -> &[MergeRecord] {
        &self.0
    }

    /// Whether no manifest member carries merge evidence.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn admit(&self, bounds: &ResourceBounds) -> Result<(), ManifestMergeRecordsError> {
        Self::admit_count(self.0.len(), bounds).map_err(crate::MergeRecordError::from)?;
        for record in &self.0 {
            record.to_bytes_bounded(bounds)?;
        }
        Ok(())
    }

    pub(super) fn admit_count(
        count: usize,
        bounds: &ResourceBounds,
    ) -> Result<(), ResourceBoundError> {
        bounds.check(
            ResourceBound::ProjectRecordCount,
            u64::try_from(count).unwrap_or(u64::MAX),
        )
    }
}

impl TryFrom<Vec<MergeRecord>> for ManifestMergeRecords {
    type Error = ManifestMergeRecordsError;

    fn try_from(records: Vec<MergeRecord>) -> Result<Self, Self::Error> {
        Self::new(records)
    }
}
