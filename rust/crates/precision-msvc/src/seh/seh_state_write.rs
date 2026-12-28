use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

/// Full-width frame-local state assignment observed in decoded code.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Builder, Serialize, Deserialize,
)]
pub struct SehStateWrite {
    /// Instruction supplying the encoded immediate value.
    pub instruction: VirtualAddress,
    /// Exact signed state value, including terminal transitions.
    pub state: i32,
}
