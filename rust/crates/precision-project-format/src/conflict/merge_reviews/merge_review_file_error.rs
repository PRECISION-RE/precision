use thiserror::Error;

use super::MergeReviewError;
use crate::{MergeRecordId, RecordFileError};

/// Refusal of a file of immutable merge reviews.
#[derive(Debug, Error)]
pub enum MergeReviewFileError {
    /// Canonical framing, encoding or resource admission failed.
    #[error("merge review file is refused")]
    File(#[from] RecordFileError),
    /// Complete review evidence or its applied action is invalid.
    #[error("merge review at line {line} is refused")]
    Review {
        /// One-based line, zero for a review offered in memory.
        line: usize,
        /// Original typed review refusal.
        #[source]
        source: precision_error_cause::Cause<Box<MergeReviewError>>,
    },
    /// A review belongs to another semantic conflict.
    #[error("merge review at line {line} belongs to {found} instead of {expected}")]
    ForeignRecord {
        /// One-based line, zero for a review offered in memory.
        line: usize,
        /// Identity named by the canonical path.
        expected: MergeRecordId,
        /// Identity of the retained review evidence.
        found: MergeRecordId,
    },
    /// Complete review records are not strictly increasing.
    #[error("merge review at line {line} does not follow the previous canonical record")]
    OutOfOrder {
        /// One-based line of the repeated or descending record.
        line: usize,
    },
}
