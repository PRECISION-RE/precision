use super::VirtualMethodIndex;
use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

/// Encoded virtual method slot; duplicate destinations retain their distinct indices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Builder, Serialize, Deserialize)]
pub struct VirtualMethodSlot {
    /// Zero-based slot index.
    pub index: VirtualMethodIndex,
    /// Address containing the encoded method pointer.
    pub slot: VirtualAddress,
    /// Encoded method address.
    pub target: VirtualAddress,
}
