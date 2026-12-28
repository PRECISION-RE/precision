use precision_binary_model::StageAddress;

use super::CodeString;
use crate::query::{FunctionName, ReferenceKind, RelationSupport};

/// One thing an instruction refers to, with what the product knows about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeReference {
    /// What it refers to; absent for a transfer whose destination is not known.
    pub destination: Option<StageAddress>,
    /// How it refers to it.
    pub kind: ReferenceKind,
    /// What supports each relation, in relation order.
    pub relations: Vec<RelationSupport>,
    /// Names the effective facts give the destination.
    pub destination_names: Vec<FunctionName>,
    /// `module!symbol` of the import the destination is the slot of, or that a thunk at the destination reaches.
    pub import: Option<String>,
    /// Strings of the report at the destination.
    pub strings: Vec<CodeString>,
    /// Indexes of the switch table that lead to the destination, in ascending order.
    pub cases: Vec<u32>,
}
