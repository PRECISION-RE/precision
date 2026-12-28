use thiserror::Error;

/// Why a text is not exactly one security identifier of the first revision.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SecurityIdentifierError {
    /// The text does not start with the prefix of the first revision.
    #[error("{text:?} does not start with {prefix}")]
    MissingPrefix {
        /// The text.
        text: String,
        /// The prefix.
        prefix: &'static str,
    },
    /// The text holds something other than the numbers of one security identifier.
    #[error("{text:?} is not exactly one security identifier")]
    NotOneIdentifier {
        /// The text.
        text: String,
    },
}
