use thiserror::Error;

/// Why a text is not an account identifier this program accepts.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AccountIdError {
    /// The text is empty.
    #[error("the account is empty")]
    Empty,
    /// The text is longer than any account identifier.
    #[error("the account is longer than {limit} characters")]
    TooLong {
        /// The most characters an account identifier holds.
        limit: usize,
    },
    /// The text holds a character no account identifier holds, which could inject a component of a descriptor.
    #[error("the account holds a character no account identifier holds")]
    ForbiddenCharacter,
}
