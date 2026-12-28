use thiserror::Error;

/// A byte count that is not the length of an x86 instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Error)]
#[error("{bytes} bytes is not an x86 instruction length")]
pub struct InstructionLengthError {
    /// The rejected byte count.
    pub bytes: u8,
}
