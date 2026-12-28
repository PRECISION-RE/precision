use precision_claims::ConflictIdParseError;
use thiserror::Error;

/// Malformed canonical conflict-file path.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ConflictPathError {
    /// Path components do not identify a file in the conflict directory.
    #[error("not a canonical conflict file path: {path}")]
    NotAConflictPath {
        /// Project-relative path supplied to the parser.
        path: String,
    },
    /// File extension is not canonical JSON Lines.
    #[error("conflict file has an invalid extension: {component}")]
    FileExtension {
        /// Complete file-name component.
        component: String,
    },
    /// File name is not a canonical conflict digest.
    #[error("conflict file has an invalid identifier: {component}")]
    Identifier {
        /// Complete file-name component.
        component: String,
        /// Canonical identifier parsing failure.
        #[source]
        source: ConflictIdParseError,
    },
}
