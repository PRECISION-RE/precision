use crate::StorageLocation;
use precision_binary_model::{BitCount, X86Register};
use thiserror::Error;

/// Invalid bit mapping for one value's calling-convention storage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum StorageError {
    /// A register slice has no bits.
    #[error("register slice has zero size")]
    ZeroRegisterSize,
    /// Register offset and size overflow their numeric domain.
    #[error("register slice offset {offset:?} and size {size:?} overflow")]
    RegisterRangeOverflow {
        /// First register bit.
        offset: BitCount,
        /// Number of bits.
        size: BitCount,
    },
    /// A slice exceeds the register's architectural width.
    #[error("slice {offset:?}+{size:?} exceeds register {register:?}")]
    OutsideRegister {
        /// Architectural register.
        register: X86Register,
        /// First register bit.
        offset: BitCount,
        /// Number of bits.
        size: BitCount,
    },
    /// A stack location has no bits.
    #[error("stack location has zero size")]
    ZeroStackSize,
    /// The represented value has no bits.
    #[error("stored value has zero size")]
    ZeroValueSize,
    /// No actual location is asserted.
    #[error("value storage has no known piece")]
    NoPieces,
    /// Piece offset and size overflow their numeric domain.
    #[error("value piece offset {offset:?} and size {size:?} overflow")]
    ValueRangeOverflow {
        /// First value bit.
        offset: BitCount,
        /// Number of bits.
        size: BitCount,
    },
    /// A piece lies beyond the represented value.
    #[error("piece {offset:?}+{size:?} exceeds value size {value_size:?}")]
    OutsideValue {
        /// First value bit.
        offset: BitCount,
        /// Number of bits.
        size: BitCount,
        /// Value width.
        value_size: BitCount,
    },
    /// Two different pieces describe the same value bits.
    #[error("value pieces starting at {first:?} and {second:?} overlap")]
    OverlappingValuePieces {
        /// Earlier piece offset.
        first: BitCount,
        /// Later piece offset.
        second: BitCount,
    },
    /// Two pieces occupy overlapping locations in the same storage identity.
    #[error("physical locations {first:?} and {second:?} overlap")]
    OverlappingLocations {
        /// Earlier physical location.
        first: StorageLocation,
        /// Later physical location.
        second: StorageLocation,
    },
}
