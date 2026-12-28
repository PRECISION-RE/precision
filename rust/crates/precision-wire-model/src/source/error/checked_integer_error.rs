use thiserror::Error;

/// A checked numeric spelling cannot represent the requested integer.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum CheckedIntegerError {
    /// The spelling contains no digits.
    #[error("source number at byte {origin} contains no integer digits for {target}")]
    Empty {
        /// Requested Rust integer type.
        target: &'static str,
        /// Absolute start of the original numeric spelling.
        origin: usize,
    },
    /// A byte is not accepted by the checked integer grammar.
    #[error("source number at byte {origin}, byte {index} is invalid for {target}")]
    InvalidDigit {
        /// Requested Rust integer type.
        target: &'static str,
        /// Absolute start of the original numeric spelling.
        origin: usize,
        /// Byte index relative to the original spelling.
        index: usize,
    },
    /// A negative spelling cannot produce an unsigned integer.
    #[error("source number at byte {origin} is negative for {target}")]
    NegativeUnsigned {
        /// Requested Rust integer type.
        target: &'static str,
        /// Absolute start of the original numeric spelling.
        origin: usize,
    },
    /// The numeric magnitude exceeds the requested integer range.
    #[error("source number at byte {origin}, byte {index} overflows {target}")]
    Overflow {
        /// Requested Rust integer type.
        target: &'static str,
        /// Absolute start of the original numeric spelling.
        origin: usize,
        /// Byte index relative to the original spelling.
        index: usize,
    },
    /// The spelling cannot be indexed on the current platform.
    #[error("source number at byte {origin} exceeds the platform index range")]
    IndexOverflow {
        /// Absolute start of the original numeric spelling.
        origin: usize,
    },
}
