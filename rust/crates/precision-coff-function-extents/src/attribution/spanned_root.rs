use std::collections::BTreeSet;

use precision_coff::CoffSectionOffset;

use crate::declaration::CoffFunctionDeclaration;

/// A top-level root with its valid declared span, which ends at `end` (exclusive).
pub(super) struct SpannedRoot {
    /// The declared root.
    pub(super) declaration: CoffFunctionDeclaration,
    /// Exclusive section offset where the root's valid span ends.
    pub(super) end: u64,
    /// Entries of the declared roots nested in this root's span.
    pub(super) nested: BTreeSet<CoffSectionOffset>,
}
