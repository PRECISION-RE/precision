use precision_coff::CoffSectionOffset;

use super::coff_byte_class::CoffByteClass;

/// One run of original bytes with its class, from `start` for `length` bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoffByteClassRange {
    /// Section offset of the first byte of the run.
    pub start: CoffSectionOffset,
    /// Number of bytes in the run.
    pub length: u64,
    /// Class shared by every byte of the run.
    pub class: CoffByteClass,
}
