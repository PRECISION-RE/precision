use precision_resource_bounds::ResourceBoundError;
use thiserror::Error;

use crate::ManifestMergeRecordsError;
use crate::codec::RecordError;
use crate::version::FormatError;

/// Rejection of a project manifest.
#[derive(Debug, Error)]
pub enum ManifestError {
    /// The manifest merge collection cannot be admitted.
    #[error("the manifest merge records are refused")]
    MergeRecords(#[source] precision_error_cause::Cause<Box<ManifestMergeRecordsError>>),
    /// A bound on the size of a project file was reached.
    #[error("the manifest exceeds a resource bound")]
    Bound(#[from] ResourceBoundError),
    /// The manifest is not terminated by a line feed.
    #[error("the manifest is not terminated by a line feed")]
    MissingFinalNewline,
    /// The manifest declares no readable format version.
    #[error("the manifest declares no readable format version")]
    UnreadableFormat(#[source] serde_json::Error),
    /// The project was written in a format this release does not read.
    #[error("the project format is not supported")]
    Format(#[from] FormatError),
    /// The manifest is not the canonical record of a manifest.
    #[error("the manifest is not a canonical manifest record")]
    Record(#[source] RecordError),
    /// The inputs are not listed in strictly ascending order.
    #[error("the inputs of the manifest are not listed in strictly ascending order")]
    InputsNotCanonical,
}

impl From<ManifestMergeRecordsError> for ManifestError {
    fn from(source: ManifestMergeRecordsError) -> Self {
        Self::MergeRecords(Box::new(source).into())
    }
}
