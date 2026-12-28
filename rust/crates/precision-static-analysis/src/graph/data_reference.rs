use bon::Builder;
use precision_binary_model::VirtualAddress;
use precision_decoder::AddressOperandKind;
use serde::{Deserialize, Serialize};

/// Encoded address evidence pointing into mapped bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Builder, Serialize, Deserialize)]
pub struct DataReference {
    /// Source instruction.
    pub source: VirtualAddress,
    /// Mapped target address.
    pub target: VirtualAddress,
    /// Memory address or unproven immediate interpretation.
    pub kind: AddressOperandKind,
}
