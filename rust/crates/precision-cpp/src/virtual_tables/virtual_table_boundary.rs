use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

/// Evidence ending a candidate pointer run; none proves a complete runtime target set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VirtualTableBoundary {
    /// Another candidate table begins at this slot.
    FollowingTable {
        /// First method slot of the following candidate.
        slot: VirtualAddress,
    },
    /// The mapped file-backed bytes end at this address.
    MappingEnd {
        /// First unavailable slot.
        slot: VirtualAddress,
    },
    /// A slot does not point to file-backed executable bytes.
    NonCodePointer {
        /// Slot ending the run.
        slot: VirtualAddress,
        /// Encoded pointer that is not classified as code.
        target: VirtualAddress,
    },
    /// Another validated complete object locator begins the following table.
    FollowingLocator {
        /// Slot containing the following locator pointer.
        slot: VirtualAddress,
    },
}
