use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

/// One indexed file-image table slot, preserving duplicate destinations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Builder, Serialize, Deserialize)]
pub struct JumpTableEntry {
    /// Unsigned index reaching this slot.
    pub index: u32,
    /// Address containing the encoded 32-bit destination.
    pub slot: VirtualAddress,
    /// Destination read from this slot.
    pub target: VirtualAddress,
}
