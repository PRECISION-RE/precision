use thiserror::Error;

/// Failure building or converting an address or an address range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum AddressError {
    /// The end of a range exceeds the 64-bit address space.
    #[error(
        "range starting at {start:#x} with length {length:#x} ends beyond the 64-bit address space"
    )]
    RangeEndOverflow {
        /// First position of the range.
        start: u64,
        /// Length of the range.
        length: u64,
    },
    /// Adding a relative address to the image base exceeds 64 bits.
    #[error("relative address {relative:#x} added to image base {image_base:#x} exceeds 64 bits")]
    AddressOverflow {
        /// Load base of the image.
        image_base: u64,
        /// Relative address added to the base.
        relative: u32,
    },
    /// An address precedes the image base it is converted against.
    #[error("address {address:#x} precedes the image base {image_base:#x}")]
    BelowImageBase {
        /// Address being converted.
        address: u64,
        /// Load base of the image.
        image_base: u64,
    },
    /// The distance from the image base does not fit a 32-bit relative address.
    #[error("distance {distance:#x} from the image base does not fit a 32-bit relative address")]
    RelativeAddressOutOfRange {
        /// Distance from the image base.
        distance: u64,
    },
}
