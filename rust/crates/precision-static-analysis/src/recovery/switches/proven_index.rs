use std::collections::BTreeSet;

use precision_binary_model::VirtualAddress;
use precision_decoder::X86Register32;

use crate::IndexBound;

/// Bound that every path to an indexed access puts on its index.
#[derive(Debug)]
pub(super) struct ProvenIndex {
    /// Number of admitted values, from zero up.
    pub(super) count: u64,
    /// Widest bound of the paths.
    pub(super) bound: IndexBound,
    /// Register holding the index at that bound.
    pub(super) register: X86Register32,
    /// Table of bytes the bounded index is read through, when there is one.
    pub(super) index_table: Option<VirtualAddress>,
    /// Whether the dispatch negates the bounded index, so the slots run downwards.
    pub(super) descending: bool,
    /// Instructions after a bound, down to the dispatch.
    pub(super) path: BTreeSet<VirtualAddress>,
}
