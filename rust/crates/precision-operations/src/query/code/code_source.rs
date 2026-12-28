use precision_binary_model::VirtualAddress;

use crate::query::{ReferenceKind, RowSupport};

/// One transfer from a function of a block into its first instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeSource {
    /// The transferring instruction.
    pub source: VirtualAddress,
    /// A branch, a jump or a switch case.
    pub kind: ReferenceKind,
    /// What supports the jump.
    pub support: RowSupport,
    /// Indexes of the switch table that lead there, in ascending order.
    pub cases: Vec<u32>,
}
