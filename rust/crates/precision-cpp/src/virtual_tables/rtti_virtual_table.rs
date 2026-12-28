use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

/// Complete-object metadata supporting a candidate virtual table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Builder, Serialize, Deserialize)]
pub struct RttiVirtualTable {
    /// Complete object locator referenced by the preceding slot.
    pub locator: VirtualAddress,
    /// Complete class's type descriptor.
    pub type_descriptor: VirtualAddress,
    /// Virtual pointer offset within the complete object.
    pub object_offset: u32,
    /// Constructor displacement offset from the locator.
    pub construction_displacement: u32,
}
