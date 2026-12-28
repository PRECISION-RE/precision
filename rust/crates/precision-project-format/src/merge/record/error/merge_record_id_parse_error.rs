use precision_binary_model::InputIdentityParseError;
use thiserror::Error;

/// Refusal of a noncanonical merge evidence digest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum MergeRecordIdParseError {
    /// The digest violates the shared lowercase SHA-256 grammar.
    #[error("merge record identity is not a canonical digest")]
    Digest(#[source] InputIdentityParseError),
}
