use precision_binary_model::InputIdentityParseError;
use thiserror::Error;

/// Invalid canonical text of a semantic type identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("not a type identifier of 64 lowercase hexadecimal characters")]
pub struct TypeIdParseError(#[source] InputIdentityParseError);
impl TypeIdParseError {
    pub(crate) const fn new(source: InputIdentityParseError) -> Self {
        Self(source)
    }
}
