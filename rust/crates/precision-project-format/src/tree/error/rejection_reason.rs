use thiserror::Error;

use super::ReadError;
use crate::entity::EntityFileError;
use crate::layout::{EntityPathError, EvidencePathError};
use crate::{ConflictFileError, ConflictPathError, MergeReviewFileError, MergeReviewPathError};

/// Why a file of the tree was not imported.
#[derive(Debug, Error)]
pub enum RejectionReason {
    /// The path is not an entity file path.
    #[error("the path is not an entity file path")]
    Path(#[from] EntityPathError),
    /// The path is not a canonical conflict review path.
    #[error("the path is not a conflict review path")]
    ConflictPath(#[from] ConflictPathError),
    /// The content is not a canonical conflict review file.
    #[error("the content is not a canonical conflict review file")]
    ConflictContent(#[source] ConflictFileError),
    /// The path is not a canonical merge-review path.
    #[error("the path is not a merge review path")]
    MergeReviewPath(#[from] MergeReviewPathError),
    /// The content is not a canonical merge-review file.
    #[error("the content is not a canonical merge review file")]
    MergeReviewContent(#[source] MergeReviewFileError),
    /// The path is not a canonical evidence file path.
    #[error("the path is not an evidence file path")]
    EvidencePath(#[from] EvidencePathError),
    /// The bytes do not hash to the address their path names.
    #[error("the bytes do not hash to the evidence address of their path")]
    EvidenceDigest,
    /// The entry is a symbolic link or another entry that is not a regular file.
    #[error("the entry is not a regular file")]
    NotARegularFile,
    /// The file cannot be read.
    #[error("the file cannot be read")]
    Read(#[from] ReadError),
    /// The content is not a canonical entity file.
    #[error("the content is not a canonical entity file")]
    Content(#[source] EntityFileError),
}
