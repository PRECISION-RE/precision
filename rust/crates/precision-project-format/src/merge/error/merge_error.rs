use thiserror::Error;

use crate::entity::EntityFileError;
use crate::layout::ProjectFileError;
use crate::manifest::ManifestError;
use crate::merge::MergeSide;
use crate::{ConflictFileError, MergeRecordError, MergeReviewFileError};

/// Failure to merge ancestor-relative versions of a project file.
#[derive(Debug, Error)]
pub enum MergeError {
    /// Generated evidence or its semantic three-way union is refused.
    #[error("the merged evidence records are refused")]
    Records(#[source] precision_error_cause::Cause<Box<MergeRecordError>>),
    /// The path is not a canonical project file.
    #[error("the path is not a file of the project tree")]
    Path(#[from] ProjectFileError),
    /// A version of an entity file is refused.
    #[error("the {side} version of the entity file is refused")]
    Entity {
        /// Version that is refused.
        side: MergeSide,
        /// Why it is refused.
        #[source]
        source: EntityFileError,
    },
    /// A version of the manifest is refused.
    #[error("the {side} version of the manifest is refused")]
    Manifest {
        /// Version that is refused.
        side: MergeSide,
        /// Why it is refused.
        #[source]
        source: ManifestError,
    },
    /// The merged entity file cannot be written.
    #[error("the merged entity file cannot be written")]
    WriteEntity(#[source] EntityFileError),
    /// The merged manifest cannot be written.
    #[error("the merged manifest cannot be written")]
    WriteManifest(#[source] ManifestError),
    /// The versions of an entity file are about different elements.
    #[error("the versions of the entity file are about different elements")]
    ElementMismatch,
    /// Review files name distinct conflicts.
    #[error("the review files name different conflicts")]
    ConflictMismatch,
    /// Two versions of one content-addressed evidence file hold different bytes.
    #[error("the versions of the evidence file {path:?} hold different bytes")]
    EvidenceVersionsDiffer {
        /// Project-relative path of the evidence file.
        path: String,
    },
    /// A review-file version is refused.
    #[error("the {side} version of the conflict review file is refused")]
    Conflict {
        /// Rejected version.
        side: MergeSide,
        /// Original canonical refusal.
        #[source]
        source: ConflictFileError,
    },
    /// Merged review output is refused.
    #[error("the merged conflict review file cannot be written")]
    WriteConflict(#[source] ConflictFileError),
    /// A merge-review version is refused.
    #[error("the {side} version of the merge review file is refused")]
    MergeReview {
        /// Rejected version.
        side: MergeSide,
        /// Original canonical refusal.
        #[source]
        source: precision_error_cause::Cause<Box<MergeReviewFileError>>,
    },
    /// Merged immutable merge reviews cannot be written.
    #[error("the merged merge review file cannot be written")]
    WriteMergeReview(#[source] precision_error_cause::Cause<Box<MergeReviewFileError>>),
}

impl From<MergeRecordError> for MergeError {
    fn from(source: MergeRecordError) -> Self {
        Self::Records(Box::new(source).into())
    }
}
