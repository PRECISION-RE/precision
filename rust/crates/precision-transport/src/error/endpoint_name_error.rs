use thiserror::Error;

/// Why a text is not the name of an endpoint this program creates.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum EndpointNameError {
    /// The text does not start with the prefix of the names this program creates.
    #[error("the name does not start with {prefix}")]
    MissingPrefix {
        /// The prefix.
        prefix: &'static str,
    },
    /// The text is longer than any name this program creates.
    #[error("the name is longer than {limit} characters")]
    TooLong {
        /// The most characters a name holds.
        limit: usize,
    },
    /// The random part has no characters.
    #[error("the random part of the name is empty")]
    EmptyRandomPart,
    /// The random part holds a character besides lowercase letters and digits.
    #[error("the random part of the name holds the forbidden character {character:?}")]
    ForbiddenCharacter {
        /// The first character outside the endpoint alphabet.
        character: char,
    },
}
