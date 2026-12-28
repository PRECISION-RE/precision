use thiserror::Error;

/// Rejection of a text that is not the lowercase hexadecimal form of a SHA-256 digest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum InputIdentityParseError {
    /// The text does not have the length of a SHA-256 digest in hexadecimal.
    #[error("an input identity has {expected} hexadecimal characters, the text has {actual} bytes")]
    WrongLength {
        /// Length of the hexadecimal form of a SHA-256 digest.
        expected: usize,
        /// Length of the text in bytes.
        actual: usize,
    },
    /// The text holds a character outside `0-9a-f`.
    #[error("an input identity holds only the lowercase hexadecimal characters 0-9 and a-f")]
    NotLowercaseHexadecimal,
}
