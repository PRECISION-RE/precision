use bon::Builder;
use precision_binary_model::VirtualAddress;
use precision_decoder::X86Register32;
use serde::{Deserialize, Serialize};

use super::{IndexBound, JumpTableEntry};

/// Indexed-jump hypothesis under an unsigned bound of the index, not a runtime closed set.
#[derive(Debug, Clone, PartialEq, Eq, Builder, Serialize, Deserialize)]
pub struct JumpTable {
    /// Indexed indirect jump instruction.
    pub dispatch: VirtualAddress,
    /// Evidence that every path to the dispatch bounds the index; the widest bound when the paths differ.
    pub bound: IndexBound,
    /// Register holding the index at the bound, or at the jump when the bound compares it in memory.
    pub index_register: X86Register32,
    /// Table of bytes that turns the index into a position of the address table, absent for a direct index.
    pub index_table: Option<VirtualAddress>,
    /// Slots in index order, with repeated destinations retained.
    pub entries: Vec<JumpTableEntry>,
}
