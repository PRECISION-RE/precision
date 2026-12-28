use thiserror::Error;

/// Rejection of a text that is not an object name.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{text:?} is not a lowercase hexadecimal object name of 40 or 64 digits")]
pub struct RevisionIdError {
    text: String,
}

impl RevisionIdError {
    pub(super) const fn new(text: String) -> Self {
        Self { text }
    }
}
