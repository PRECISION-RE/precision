use precision_binary_model::VirtualAddress;
use precision_decoder::{DecodeError, DecodedInstruction};

/// One item of a linear sweep: an instruction, or a byte that starts none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SweepEntry {
    /// An instruction the decoder read.
    Instruction {
        /// Address of its first byte.
        address: VirtualAddress,
        /// What the decoder read; boxed because the decoded record is far larger than the Invalid variant.
        instruction: Box<DecodedInstruction>,
    },
    /// A byte at which the decoder read no instruction.
    Invalid {
        /// Address of the byte.
        address: VirtualAddress,
        /// The byte.
        byte: u8,
        /// Why the decoder gave no instruction.
        error: DecodeError,
    },
}

impl SweepEntry {
    /// Address of the first byte of the entry.
    #[must_use]
    pub const fn address(&self) -> VirtualAddress {
        match self {
            Self::Instruction { address, .. } | Self::Invalid { address, .. } => *address,
        }
    }

    /// Number of bytes the entry covers.
    #[must_use]
    pub const fn length(&self) -> u8 {
        match self {
            Self::Instruction { instruction, .. } => instruction.length().get(),
            Self::Invalid { .. } => 1,
        }
    }
}
