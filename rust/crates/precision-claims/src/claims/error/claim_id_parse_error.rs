use precision_binary_model::InputIdentityParseError;
use thiserror::Error;

/// Rejection of a text that is not the lowercase hexadecimal form of an identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("not an identifier of 64 lowercase hexadecimal characters")]
pub struct ClaimIdParseError(#[source] InputIdentityParseError);

impl ClaimIdParseError {
    /// Rejection caused by `source`.
    #[must_use]
    pub const fn new(source: InputIdentityParseError) -> Self {
        Self(source)
    }
}
