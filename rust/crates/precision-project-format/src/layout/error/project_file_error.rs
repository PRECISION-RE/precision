use crate::{ConflictPathError, EntityPathError, EvidencePathError, MergeReviewPathError};
use thiserror::Error;

/// Invalid project-relative path with its original record-domain parser failure.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ProjectFileError {
    /// Entity grammar rejection.
    #[error("project entity path is refused")]
    Entity(#[from] EntityPathError),
    /// Conflict review grammar rejection.
    #[error("project conflict path is refused")]
    Conflict(#[from] ConflictPathError),
    /// Merge review grammar rejection.
    #[error("project merge review path is refused")]
    MergeReview(#[from] MergeReviewPathError),
    /// Evidence file grammar rejection.
    #[error("project evidence path is refused")]
    Evidence(#[from] EvidencePathError),
}
