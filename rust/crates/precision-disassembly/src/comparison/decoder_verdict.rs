use precision_decoder::{DecodeError, DecodedInstruction, InstructionLength, Mnemonic};

/// What one decoder made of the bytes at one address: an instruction as far as the comparison looks at it, or no
/// instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecoderVerdict {
    /// The decoder read an instruction.
    Decoded {
        /// Its length in bytes.
        length: InstructionLength,
        /// Its mnemonic in the decoder's spelling.
        mnemonic: Mnemonic,
    },
    /// The decoder read no instruction.
    Failed(DecodeError),
}

impl DecoderVerdict {
    /// The verdict of a decoder that gave `result`.
    #[must_use]
    pub fn of(result: Result<&DecodedInstruction, DecodeError>) -> Self {
        match result {
            Ok(instruction) => Self::Decoded {
                length: instruction.length(),
                mnemonic: instruction.mnemonic().clone(),
            },
            Err(error) => Self::Failed(error),
        }
    }

    /// The length of the instruction, `None` when the decoder read none.
    #[must_use]
    pub const fn length(&self) -> Option<InstructionLength> {
        match self {
            Self::Decoded { length, .. } => Some(*length),
            Self::Failed(_) => None,
        }
    }

    /// Whether this verdict and `other` agree on what the comparison checks: two decoders agree when both read
    /// the same length and the same mnemonic, or when both read no instruction.
    #[must_use]
    pub fn agrees_with(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Failed(_), Self::Failed(_)) => true,
            (
                Self::Decoded { length, mnemonic },
                Self::Decoded {
                    length: other_length,
                    mnemonic: other_mnemonic,
                },
            ) => length == other_length && mnemonic == other_mnemonic,
            _ => false,
        }
    }
}
