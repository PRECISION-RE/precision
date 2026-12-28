use connectrpc::{ConnectError, ErrorCode};
use precision_claims::ConflictId;
use precision_project_format::ConflictReviewRevision;

/// Canonical conflict identity and review revision admission at the operation boundary.
#[derive(Debug, Clone, Copy)]
pub struct ConflictInputMapping;
impl ConflictInputMapping {
    /// Strict lowercase conflict identifier with its typed parse refusal.
    ///
    /// # Errors
    /// `InvalidArgument` with the original conflict digest error.
    pub fn conflict(text: &str) -> Result<ConflictId, ConnectError> {
        text.parse().map_err(|error| {
            ConnectError::new(
                ErrorCode::InvalidArgument,
                "the conflict identity is invalid",
            )
            .with_source(error)
        })
    }
    /// Strict lowercase complete evidence revision with its typed parse refusal.
    ///
    /// # Errors
    /// `InvalidArgument` with the original revision digest error.
    pub fn revision(text: &str) -> Result<ConflictReviewRevision, ConnectError> {
        text.parse().map_err(|error| {
            ConnectError::new(
                ErrorCode::InvalidArgument,
                "the conflict review revision is invalid",
            )
            .with_source(error)
        })
    }
}
