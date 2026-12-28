use precision_binary_model::X86Register32;

use super::ValuePlace;

/// Assignment of a full register from a part of one or from memory, extended with zeros.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValueLoad {
    /// Register that receives the value.
    pub destination: X86Register32,
    /// Place of the value before the instruction.
    pub source: ValuePlace,
}
