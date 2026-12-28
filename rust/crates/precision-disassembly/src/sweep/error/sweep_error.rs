use thiserror::Error;

/// Why a sweep cannot start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum SweepError {
    /// The bytes would run past the end of the address space from their start address.
    #[error("{length} bytes from address {start:#x} run past the end of the address space")]
    RangeOverflowsAddressSpace {
        /// First address of the bytes.
        start: u64,
        /// Number of bytes.
        length: u64,
    },
}
