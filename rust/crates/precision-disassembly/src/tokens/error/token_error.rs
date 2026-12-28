use thiserror::Error;

/// Why tokens cannot be encoded or decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum TokenError {
    /// A token does not come after the one before it.
    #[error("token {index} does not come after token {previous}", previous = .index - 1)]
    OutOfOrder {
        /// Index of the token that breaks the order.
        index: usize,
    },
    /// A token starts inside the one before it.
    #[error("token {index} overlaps the token before it")]
    Overlapping {
        /// Index of the token that overlaps.
        index: usize,
    },
    /// The data are not a whole number of five-integer tokens.
    #[error("{length} integers are not a whole number of five-integer tokens")]
    IncompleteToken {
        /// Number of integers given.
        length: usize,
    },
    /// A position or an extent exceeds 32 bits.
    #[error("token {index} reaches beyond 32 bits")]
    PositionOverflow {
        /// Index of the token whose position overflows.
        index: usize,
    },
}
