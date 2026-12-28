use bon::Builder;
use precision_binary_model::{VirtualAddress, X86Register32};
use serde::{Deserialize, Serialize};

use super::VirtualPointerWriteOrigin;

/// Encoded store of a candidate table address; object identity remains unproven.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Builder, Serialize, Deserialize)]
pub struct ObjectVirtualPointerWrite {
    /// Candidate instruction address.
    pub instruction: VirtualAddress,
    /// Evidence for the instruction boundary.
    pub origin: VirtualPointerWriteOrigin,
    /// Register supplying the memory base.
    pub base: X86Register32,
    /// Signed byte displacement relative to that register.
    pub displacement: i32,
}
