use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

/// Instructions that bound the index of an indexed jump.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum IndexBound {
    /// An unsigned comparison with a constant, and the branch that leaves on the values past it.
    Guard {
        /// Comparison supplying the unsigned upper bound.
        comparison: VirtualAddress,
        /// Conditional branch excluding out-of-range indices.
        guard: VirtualAddress,
        /// Successor of the guard for out-of-range indices.
        default_target: VirtualAddress,
    },
    /// A bitwise and that keeps the low bits of the index, so no index is out of range.
    Mask {
        /// Instruction that masks the index.
        instruction: VirtualAddress,
    },
}
