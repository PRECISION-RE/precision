use precision_binary_model::{StageAddress, VirtualAddress};

use super::{ReferenceKind, RelationSupport};

/// One source and one thing it refers to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReferenceRow {
    /// The referring instruction, or the table slot holding a pointer.
    pub source: StageAddress,
    /// What it refers to, absent for a transfer whose destination nothing states.
    pub destination: Option<StageAddress>,
    /// How it refers to it.
    pub kind: ReferenceKind,
    /// What supports each relation of the row, in relation order.
    pub relations: Vec<RelationSupport>,
    /// Entries of the functions holding the source, in address order.
    pub containing_functions: Vec<VirtualAddress>,
}
