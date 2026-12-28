use precision_binary_model::VirtualAddress;

use super::sweep_entry::SweepEntry;
use crate::DisassemblyDocument;

/// The result of a linear sweep: its entries, in address order, covering every byte once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disassembly {
    start: VirtualAddress,
    entries: Vec<SweepEntry>,
    document: DisassemblyDocument,
}

#[bon::bon]
impl Disassembly {
    #[builder]
    pub(super) fn new(
        start: VirtualAddress,
        entries: Vec<SweepEntry>,
        document: DisassemblyDocument,
    ) -> Self {
        Self {
            start,
            entries,
            document,
        }
    }

    /// Address of the first byte swept.
    #[must_use]
    pub const fn start(&self) -> VirtualAddress {
        self.start
    }

    /// The entries, in address order.
    #[must_use]
    pub fn entries(&self) -> &[SweepEntry] {
        &self.entries
    }

    /// The presentation admitted within the sweep's cumulative resource scope.
    #[must_use]
    pub const fn document(&self) -> &DisassemblyDocument {
        &self.document
    }

    /// Transfers the admitted presentation without rebuilding its buffers.
    #[must_use]
    pub fn into_document(self) -> DisassemblyDocument {
        self.document
    }

    /// Number of bytes the entries cover.
    #[must_use]
    pub fn byte_count(&self) -> u64 {
        self.entries
            .iter()
            .map(|entry| u64::from(entry.length()))
            .sum()
    }

    /// Number of entries that are instructions.
    #[must_use]
    pub fn instruction_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| matches!(entry, SweepEntry::Instruction { .. }))
            .count()
    }
}
