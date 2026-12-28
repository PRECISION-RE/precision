use thiserror::Error;

use crate::MergeRecordIdParseError;

/// Malformed canonical merge-review file path.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MergeReviewPathError {
    /// Components do not identify a merge-review file.
    #[error("not a canonical merge review file path: {path}")]
    NotAMergeReviewPath {
        /// Project-relative path offered to the parser.
        path: String,
    },
    /// Extension is not canonical JSON Lines.
    #[error("merge review file has an invalid extension: {component}")]
    FileExtension {
        /// Complete file-name component.
        component: String,
    },
    /// File stem is not a semantic merge record identity.
    #[error("merge review file has an invalid identifier: {component}")]
    Identifier {
        /// Complete file-name component.
        component: String,
        /// Original checked digest refusal.
        #[source]
        source: MergeRecordIdParseError,
    },
}
