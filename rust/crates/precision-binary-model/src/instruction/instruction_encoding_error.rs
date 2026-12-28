use crate::ByteCount;
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

use super::{InstructionByteSpan, InstructionLength};

/// Invalid original encoded-field coverage inside one instruction.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    thiserror::Error,
    WireModel,
    WireSource,
)]
#[wire(view = InstructionEncodingErrorView)]
#[wire_source(error = InstructionEncodingSourceError, constructed, buffered_error = InstructionEncodingBufferedSourceError)]
pub enum InstructionEncodingError {
    /// An encoded field cannot be empty.
    #[error("instruction byte field at {offset:?} is empty")]
    Empty {
        /// Requested original byte offset.
        offset: ByteCount,
    },
    /// The complete field endpoint exceeds the byte-count domain.
    #[error("instruction byte field at {offset:?} with {length:?} bytes overflows")]
    EndOverflow {
        /// Requested original offset.
        offset: ByteCount,
        /// Requested complete field width.
        length: ByteCount,
    },
    /// The complete encoded field exceeds the architectural instruction width.
    #[error(
        "instruction byte field at {offset:?} with {length:?} bytes exceeds the architectural width"
    )]
    ArchitecturalWidth {
        /// Requested original offset.
        offset: ByteCount,
        /// Requested complete field width.
        length: ByteCount,
    },
    /// A valid architectural span does not fit this actual instruction.
    #[error("instruction byte field {span:?} exceeds instruction length {instruction:?}")]
    OutsideInstruction {
        /// Complete original encoded-field span.
        span: InstructionByteSpan,
        /// Actual decoded instruction width.
        instruction: InstructionLength,
    },
    /// Different original encoded fields overlap.
    #[error("instruction byte fields {first:?} and {second:?} overlap")]
    Overlap {
        /// First retained field.
        first: InstructionByteSpan,
        /// Second retained field.
        second: InstructionByteSpan,
    },
}
