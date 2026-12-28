use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_version_control::VersionControlError;
use thiserror::Error;

use super::HistoricalMergeAttemptError;
use crate::{
    HistoricalMergeError, HistoricalMergeFailure, MergeEvidence, MergeProvenance, MergeRecord,
    MergeRecordError,
};

/// Bounded canonical refusal evidence with its complete original runtime cause.
#[derive(Debug, Error)]
#[error("historical merge evaluation is not complete")]
pub struct HistoricalMergeNotEvaluable {
    record: MergeRecord,
    #[source]
    source: HistoricalMergeError,
}

impl HistoricalMergeNotEvaluable {
    pub(in crate::merge::evaluation::project) fn for_error(
        provenance: &MergeProvenance,
        error: HistoricalMergeError,
        bounds: &ResourceBounds,
    ) -> Result<Self, HistoricalMergeAttemptError> {
        let evidence = MergeEvidence::NotEvaluable {
            failure: Box::new(HistoricalMergeFailure::from(&error)),
            resource: resource_refusal(&error),
        };
        let record = bounds
            .check(ResourceBound::ProjectRecordCount, 1)
            .map_err(MergeRecordError::from)
            .and_then(|()| {
                MergeRecord::builder()
                    .merge(evidence)
                    .provenance(vec![provenance.clone()])
                    .bounds(bounds)
                    .build()
            });
        match record {
            Ok(record) => Ok(Self {
                record,
                source: error,
            }),
            Err(source) => Err(HistoricalMergeAttemptError::Record {
                revision: provenance.merge().clone(),
                evaluation: Box::new(error).into(),
                source: Box::new(source).into(),
            }),
        }
    }

    /// Canonical manifest-carried evidence; its presence never certifies history completion.
    #[must_use]
    pub const fn record(&self) -> &MergeRecord {
        &self.record
    }

    /// Original evaluation failure with concrete backend and parser sources intact.
    #[must_use]
    pub const fn error(&self) -> &HistoricalMergeError {
        &self.source
    }
}

fn resource_refusal(error: &HistoricalMergeError) -> Option<ResourceBoundError> {
    let mut current: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(error) = current {
        if let Some(bound) = error.downcast_ref::<ResourceBoundError>() {
            return Some(*bound);
        }
        if let Some(VersionControlError::HistoricalFileTooLarge {
            limit_bytes,
            actual_bytes,
            ..
        }) = error.downcast_ref::<VersionControlError>()
        {
            return Some(ResourceBoundError::LimitReached {
                bound: ResourceBound::ProjectFileSize,
                limit: *limit_bytes,
                attempted: *actual_bytes,
            });
        }
        current = error.source();
    }
    None
}
