use bon::Builder;
use serde::{Deserialize, Serialize};

/// MSVC pointer-to-member displacement; virtual offsets require the object's vbtable.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Builder, Serialize, Deserialize,
)]
pub struct MemberDisplacement {
    /// Displacement within the containing object or virtual base.
    pub member_offset: i32,
    /// Offset of the vbtable pointer, or -1 for a nonvirtual base.
    pub vbtable_pointer_offset: i32,
    /// Byte offset of the virtual-base displacement within the vbtable.
    pub vbtable_entry_offset: i32,
}
