use precision_attribution::TrackedAttribution;
use precision_resource_bounds::ResourceBounds;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use super::merge_review_content::MergeReviewContent;
use super::merge_review_wire::MergeReviewWire;
use super::{MergeResolution, MergeReviewError};
use crate::codec::admit_record_size;
use crate::{MergeRecord, MergeRecordId, RecordError, encode_record};

/// Immutable merge evidence, original reviewer and optional applied resolution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "MergeReviewWire")]
pub struct MergeReview {
    merge_review: MergeReviewContent,
}

#[bon::bon]
impl MergeReview {
    /// Complete attributed review admitted against the whole-record budget.
    ///
    /// # Errors
    /// [`MergeReviewError`] for inconsistent choices, canonical errors or exceeded bounds.
    #[builder]
    pub fn new(
        record: MergeRecord,
        reviewed_by: TrackedAttribution,
        resolution: Option<MergeResolution>,
        bounds: &ResourceBounds,
    ) -> Result<Self, MergeReviewError> {
        let review = Self::validated(MergeReviewContent {
            record,
            reviewed_by,
            resolution,
        })?;
        review.to_bytes_bounded(bounds)?;
        Ok(review)
    }

    fn validated(merge_review: MergeReviewContent) -> Result<Self, MergeReviewError> {
        if let Some(resolution) = &merge_review.resolution {
            resolution.validate_for(merge_review.record.evidence())?;
        }
        Ok(Self { merge_review })
    }

    /// Complete reviewed evidence and original merge provenance.
    #[must_use]
    pub const fn record(&self) -> &MergeRecord {
        &self.merge_review.record
    }

    /// Semantic conflict identity, independent of reviewer and provenance.
    ///
    /// # Errors
    /// [`RecordError`] when evidence cannot be canonically encoded.
    pub fn record_id(&self) -> Result<MergeRecordId, RecordError> {
        self.record().identity()
    }

    /// Reviewer attribution retained at the project's tracking level.
    #[must_use]
    pub const fn reviewed_by(&self) -> &TrackedAttribution {
        &self.merge_review.reviewed_by
    }

    /// Applied choice, absent for an attention-only acknowledgement.
    #[must_use]
    pub const fn resolution(&self) -> Option<&MergeResolution> {
        self.merge_review.resolution.as_ref()
    }

    /// Canonical complete review record without a line terminator.
    ///
    /// # Errors
    /// [`MergeReviewError`] retaining canonical or resource admission failures.
    pub fn to_bytes_bounded(&self, bounds: &ResourceBounds) -> Result<Vec<u8>, MergeReviewError> {
        let bytes = encode_record(self)?;
        admit_record_size(&bytes, bounds)?;
        Ok(bytes)
    }

    /// Admit raw size before validating the exact canonical review bytes.
    ///
    /// # Errors
    /// [`MergeReviewError`] preserving typed evidence, action, codec and bound failures.
    pub fn parse(bytes: &[u8], bounds: &ResourceBounds) -> Result<Self, MergeReviewError> {
        admit_record_size(bytes, bounds)?;
        let wire: MergeReviewWire<&RawValue> =
            serde_json::from_slice(bytes).map_err(RecordError::Malformed)?;
        let content = wire.merge_review;
        let review = Self::validated(MergeReviewContent {
            record: MergeRecord::parse(content.record.get().as_bytes(), bounds)?,
            reviewed_by: content.reviewed_by,
            resolution: content.resolution,
        })?;
        if encode_record(&review)? != bytes {
            return Err(RecordError::NotCanonical.into());
        }
        Ok(review)
    }
}

impl TryFrom<MergeReviewWire> for MergeReview {
    type Error = MergeReviewError;

    fn try_from(wire: MergeReviewWire) -> Result<Self, Self::Error> {
        Self::validated(wire.merge_review)
    }
}
