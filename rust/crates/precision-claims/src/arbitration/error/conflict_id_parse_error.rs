use precision_binary_model::InputIdentityParseError;
use thiserror::Error;

/// Noncanonical conflict identifier text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("not a conflict identifier of 64 lowercase hexadecimal characters")]
pub struct ConflictIdParseError(#[source] InputIdentityParseError);
impl ConflictIdParseError {
    /// Invalid canonical digest supplied by the identity parser.
    #[must_use]
    pub const fn new(source: InputIdentityParseError) -> Self {
        Self(source)
    }
}
