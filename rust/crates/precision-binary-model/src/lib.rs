//! Identity, address spaces and image stages of an analysed binary.

#![forbid(unsafe_code)]

mod address;
mod architecture;
mod identity;
mod instruction;
mod registers;
mod size;
mod stage;

pub use address::{
    Address, AddressError, AddressRange, FileOffset, RelativeVirtualAddress, VirtualAddress,
};
pub use architecture::Machine;
pub use identity::{InputIdentity, InputIdentityHasher, InputIdentityParseError, SHA256_HEX_CHARS};
pub use instruction::{
    DecodeError, InstructionByteSpan, InstructionEncodingError, InstructionLength,
    InstructionLengthError, MAX_INSTRUCTION_LENGTH,
};
pub use stage::{
    ImageStage, MappedSegment, StageAddress, StageMapping, StageMappingError, StageRange,
};

pub use registers::X86Register32;
pub use registers::X86SegmentRegister;

pub use size::ByteCount;

pub use registers::{RegisterIndexError, X86Register, X86RegisterIndex};
pub use size::ElementCount;
pub use size::{BitCount, ByteDisplacement};

pub use identity::InputIdentitySourceError;
pub use stage::StageAddressSourceError;
