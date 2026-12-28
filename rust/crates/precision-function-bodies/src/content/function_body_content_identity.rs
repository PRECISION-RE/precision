use precision_binary_model::InputIdentity;
use std::fmt;

/// Domain-separated exact body-content digest, distinct from an original input identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FunctionBodyContentIdentity(pub(crate) InputIdentity);

impl FunctionBodyContentIdentity {
    /// Complete underlying SHA-256 digest bytes.
    pub const fn digest(&self) -> &[u8] {
        self.0.digest()
    }
}

impl fmt::Display for FunctionBodyContentIdentity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, formatter)
    }
}
