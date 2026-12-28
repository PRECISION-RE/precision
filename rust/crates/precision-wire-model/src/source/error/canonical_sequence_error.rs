use thiserror::Error;

/// Order failure of a streamed canonical sequence.
#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
pub enum CanonicalSequenceError {
    /// An element is not in order after its predecessor; the first such element is reported.
    #[error("sequence element {position} is out of canonical order")]
    NotCanonical {
        /// Zero-based position of the first element out of order.
        position: usize,
    },
}
