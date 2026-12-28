use precision_resource_bounds::ResourceBounds;

use super::{MergeReview, MergeReviewFileError, MergeReviewPath};
use crate::codec::{CanonicalLines, canonical_set, encode_records};
use crate::{MergeRecordId, RecordFileError};

/// Immutable attributed reviews of one semantic merge record, sorted by complete canonical bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeReviewFile {
    record: MergeRecordId,
    reviews: Vec<MergeReview>,
}

impl MergeReviewFile {
    /// Canonical review set retaining distinct reviewers, provenance and actions.
    ///
    /// # Errors
    /// [`MergeReviewFileError`] for foreign evidence or canonical encoding failure.
    pub fn new(
        record: MergeRecordId,
        reviews: impl IntoIterator<Item = MergeReview>,
    ) -> Result<Self, MergeReviewFileError> {
        let mut checked = Vec::new();
        for review in reviews {
            Self::check_subject(record, &review, 0)?;
            checked.push(review);
        }
        let reviews =
            canonical_set(checked).map_err(|source| RecordFileError::Record { line: 0, source })?;
        Ok(Self { record, reviews })
    }

    /// Absent canonical file without any review records.
    #[must_use]
    pub const fn empty(record: MergeRecordId) -> Self {
        Self {
            record,
            reviews: Vec::new(),
        }
    }

    /// Semantic merge identity reviewed by every retained record.
    #[must_use]
    pub const fn record(&self) -> MergeRecordId {
        self.record
    }

    /// Canonical path of this review set.
    #[must_use]
    pub const fn path(&self) -> MergeReviewPath {
        MergeReviewPath::for_record(self.record)
    }

    /// Complete immutable reviews in canonical byte order.
    #[must_use]
    pub fn reviews(&self) -> &[MergeReview] {
        &self.reviews
    }

    /// Whether the canonical file must be absent.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.reviews.is_empty()
    }

    /// Canonical JSON Lines with a terminator after every review.
    ///
    /// # Errors
    /// [`MergeReviewFileError::File`] preserving the original codec refusal.
    pub fn to_bytes(&self) -> Result<Vec<u8>, MergeReviewFileError> {
        Ok(encode_records(&self.reviews, None)?)
    }

    /// Canonical bytes admitted against complete record, count and file budgets.
    ///
    /// # Errors
    /// [`MergeReviewFileError::File`] retaining the exact bound or codec refusal.
    pub fn to_bytes_bounded(
        &self,
        bounds: &ResourceBounds,
    ) -> Result<Vec<u8>, MergeReviewFileError> {
        Ok(encode_records(&self.reviews, Some(bounds))?)
    }

    /// Read exact canonical reviews belonging to the requested record identity.
    ///
    /// # Errors
    /// [`MergeReviewFileError`] with exact line, subject, ordering, framing or bound failure.
    pub fn parse(
        record: MergeRecordId,
        bytes: &[u8],
        bounds: &ResourceBounds,
    ) -> Result<Self, MergeReviewFileError> {
        let mut reviews = Vec::new();
        let mut previous: Option<&[u8]> = None;
        for line in CanonicalLines::new(bytes, bounds)? {
            let (number, line) = line?;
            let review = MergeReview::parse(line, bounds).map_err(|source| {
                MergeReviewFileError::Review {
                    line: number,
                    source: Box::new(source).into(),
                }
            })?;
            Self::check_subject(record, &review, number)?;
            if previous.is_some_and(|previous| previous >= line) {
                return Err(MergeReviewFileError::OutOfOrder { line: number });
            }
            previous = Some(line);
            reviews.push(review);
        }
        Ok(Self { record, reviews })
    }

    fn check_subject(
        record: MergeRecordId,
        review: &MergeReview,
        line: usize,
    ) -> Result<(), MergeReviewFileError> {
        let found = review
            .record_id()
            .map_err(|source| RecordFileError::Record { line, source })?;
        if found != record {
            return Err(MergeReviewFileError::ForeignRecord {
                line,
                expected: record,
                found,
            });
        }
        Ok(())
    }
}
