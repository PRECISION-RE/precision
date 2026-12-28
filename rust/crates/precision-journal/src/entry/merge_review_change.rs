use precision_project_format::{MergeRecordId, MergeReview, MergeReviewFile, MergeReviewFileError};
use serde::{Deserialize, Serialize};

use crate::ContentDigest;

/// Complete immutable merge-review images for replay, checkpoint and reversal.
#[derive(Debug, Clone, PartialEq, Eq, bon::Builder, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MergeReviewChange {
    record: MergeRecordId,
    before: Vec<MergeReview>,
    after: Vec<MergeReview>,
}

impl MergeReviewChange {
    /// Complete change between review files of the same semantic merge record.
    #[must_use]
    pub fn between(before: &MergeReviewFile, after: &MergeReviewFile) -> Self {
        Self {
            record: after.record(),
            before: before.reviews().to_vec(),
            after: after.reviews().to_vec(),
        }
    }

    /// Semantic merge record whose review file changes.
    #[must_use]
    pub const fn record(&self) -> MergeRecordId {
        self.record
    }

    /// Original canonical file, empty when absent.
    ///
    /// # Errors
    /// [`MergeReviewFileError`] preserving invalid carrier or encoding causes.
    pub fn before_file(&self) -> Result<MergeReviewFile, MergeReviewFileError> {
        MergeReviewFile::new(self.record, self.before.iter().cloned())
    }

    /// Resulting canonical file, empty when removed.
    ///
    /// # Errors
    /// [`MergeReviewFileError`] preserving invalid carrier or encoding causes.
    pub fn after_file(&self) -> Result<MergeReviewFile, MergeReviewFileError> {
        MergeReviewFile::new(self.record, self.after.iter().cloned())
    }

    /// Complete required preimage digest, including canonical line terminators.
    ///
    /// # Errors
    /// [`MergeReviewFileError`] for invalid retained review evidence.
    pub fn before_digest(&self) -> Result<ContentDigest, MergeReviewFileError> {
        Ok(ContentDigest::of(&self.before_file()?.to_bytes()?))
    }

    /// Complete resulting file digest, including canonical line terminators.
    ///
    /// # Errors
    /// [`MergeReviewFileError`] for invalid retained review evidence.
    pub fn after_digest(&self) -> Result<ContentDigest, MergeReviewFileError> {
        Ok(ContentDigest::of(&self.after_file()?.to_bytes()?))
    }
}
