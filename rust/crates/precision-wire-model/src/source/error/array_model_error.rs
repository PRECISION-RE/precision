use std::error::Error;

use thiserror::Error;

use super::SequenceModelError;

/// Original length or element failure of a fixed-length array source.
#[derive(Debug, Error)]
pub enum ArrayModelError<Element: Error + 'static> {
    /// The source supplies a different number of elements than the array declares.
    #[error("array source has {actual} elements, expected {expected}")]
    Length {
        /// Number of elements the array declares.
        expected: usize,
        /// Number of elements the source supplies.
        actual: usize,
    },
    /// The sequence model refused the source.
    #[error("invalid array source")]
    Sequence(#[from] SequenceModelError<Element>),
}
