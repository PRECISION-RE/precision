use precision_binary_model::InputIdentityParseError;
use thiserror::Error;

/// Refusal of a noncanonical conflict review revision digest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ConflictReviewRevisionParseError {
    /// Revision text violates the canonical digest grammar.
    #[error("conflict review revision is not a canonical digest")]
    Digest(#[source] InputIdentityParseError),
}
