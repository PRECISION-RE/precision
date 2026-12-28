use thiserror::Error;

/// Rejection of a text as a mnemonic.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MnemonicError {
    /// The text is empty.
    #[error("a mnemonic is not empty")]
    Empty,
    /// The text is longer than a mnemonic can be.
    #[error("a mnemonic of {length} bytes exceeds the limit of {max} bytes")]
    TooLong {
        /// Length of the text, in bytes.
        length: usize,
        /// Longest accepted length, in bytes.
        max: usize,
    },
    /// The text holds a character a mnemonic does not.
    #[error("{character:?} is not a character of a mnemonic")]
    ForbiddenCharacter {
        /// The first character that is not a letter, a digit or an underscore.
        character: char,
    },
}
