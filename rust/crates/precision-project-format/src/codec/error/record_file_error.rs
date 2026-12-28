use crate::RecordError;
use precision_resource_bounds::ResourceBoundError;
use thiserror::Error;

/// Invalid framing, canonical record or resource admission in a JSONL file.
#[derive(Debug, Error)]
pub enum RecordFileError {
    /// Configured canonical file, record or record-count budget was exceeded.
    #[error("canonical record file exceeds a resource bound")]
    Bound(#[from] ResourceBoundError),
    /// An absent file has no parseable records.
    #[error("canonical record file is empty")]
    Empty,
    /// The final record has no line-feed terminator.
    #[error("last canonical record has no line-feed terminator")]
    MissingFinalNewline,
    /// One line has no record.
    #[error("line {line} holds no canonical record")]
    BlankLine {
        /// One-based record line.
        line: usize,
    },
    /// A record cannot be encoded in canonical form.
    #[error("line {line} is not a canonical record")]
    Record {
        /// One-based record line.
        line: usize,
        /// Original canonical codec failure.
        #[source]
        source: RecordError,
    },
}
