use thiserror::Error;

/// Incomplete emission into an exactly sized storage reservation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ReservedFillError {
    /// The emitter completed before filling the reservation.
    #[error("reserved emission wrote {written} bytes of {expected}")]
    Short {
        /// Exact reservation length in bytes.
        expected: usize,
        /// Actual accepted bytes.
        written: usize,
    },
    /// A write requested more bytes than the reservation could retain.
    #[error("reserved emission requested {additional} bytes after {written} of {expected}")]
    Long {
        /// Exact reservation length in bytes.
        expected: usize,
        /// Bytes accepted before the refused write.
        written: usize,
        /// Requested bytes in the first refused write.
        additional: usize,
    },
}
