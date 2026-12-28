use thiserror::Error;

/// Rejection of a string that is not the canonical decimal form of its integer type.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DecimalStringError {
    /// The text is not a decimal number fitting its integer type.
    #[error("not a decimal number fitting its integer type: {text:?}")]
    NotADecimalNumber {
        /// Start of the offending text.
        text: String,
    },
    /// The text differs from the normalized decimal representation.
    #[error("not the canonical decimal form: {text:?}")]
    NotCanonical {
        /// Start of the offending text.
        text: String,
    },
}
