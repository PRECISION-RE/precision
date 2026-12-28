use std::collections::{BTreeMap, BTreeSet};

use precision_binary_model::VirtualAddress;
use precision_claims::CrossReferenceKind;
use precision_decoder::AddressOperandKind;
use precision_static_analysis::{BasicBlock, ControlFlowEdge, EdgeKind, StaticAnalysis};

use super::ReferenceKind;
use super::interval_index::{Interval, IntervalIndex};

#[cfg(test)]
mod tests;

/// What the report records from one source to one destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ReportReference {
    pub(super) source: VirtualAddress,
    /// Absent for a transfer whose destination the report does not know.
    pub(super) destination: Option<VirtualAddress>,
    /// The transfer of the source instruction, when it makes one.
    pub(super) transfer: Option<ReferenceKind>,
    /// The operand or the table slot that names the destination, when one does.
    pub(super) data: Option<ReferenceKind>,
}

impl ReportReference {
    /// The transfer when there is one, and the operand or slot otherwise.
    pub(super) fn kind(self) -> ReferenceKind {
        // A row is built from a transfer or from a data occurrence, so one of the two is present.
        self.transfer
            .or(self.data)
            .unwrap_or(ReferenceKind::UnresolvedTransfer)
    }

    /// Every relation the report records between the two ends.
    pub(super) fn relations(self) -> impl Iterator<Item = CrossReferenceKind> {
        [self.transfer, self.data]
            .into_iter()
            .flatten()
            .map(ReferenceKind::relation)
    }

    /// The relation of the call, jump or branch to an encoded destination that the source instruction makes,
    /// when the row is one.
    pub(super) fn direct_relation(self) -> Option<CrossReferenceKind> {
        match self.transfer {
            Some(
                kind @ (ReferenceKind::Call | ReferenceKind::TailCall | ReferenceKind::Branch),
            ) => Some(kind.relation()),
            _ => None,
        }
    }

    /// Whether the destination is the slot a transfer reads its pointer from.
    pub(super) fn is_through_slot(self) -> bool {
        matches!(
            self.transfer,
            Some(ReferenceKind::CallThroughSlot | ReferenceKind::JumpThroughSlot)
        )
    }
}

/// Lookups of one report, built once and shared by every query of the same stored bytes.
#[derive(Debug)]
pub(super) struct ReportIndex {
    /// One row per source and destination, ordered by source and then destination.
    references: Vec<ReportReference>,
    /// Positions in `references` of the rows with a destination, ordered by destination and then source.
    by_destination: Vec<usize>,
    /// Blocks of every candidate.
    blocks: IntervalIndex,
    /// Position in the report of the candidate of each entry.
    candidates: BTreeMap<VirtualAddress, usize>,
    /// Position in the report of the indexed table of each dispatch.
    tables: BTreeMap<VirtualAddress, usize>,
    /// Positions in the report of the strings at each address, one for each encoding.
    strings: BTreeMap<VirtualAddress, Vec<usize>>,
}

impl ReportIndex {
    pub(super) fn new(report: &StaticAnalysis) -> Self {
        let references = references(report);
        let mut by_destination: Vec<usize> = (0..references.len())
            .filter(|&position| {
                references
                    .get(position)
                    .is_some_and(|row| row.destination.is_some())
            })
            .collect();
        by_destination.sort_unstable_by_key(|&position| {
            references
                .get(position)
                .map(|row| (row.destination, row.source))
        });
        let blocks = IntervalIndex::new(
            report
                .functions
                .iter()
                .flat_map(|function| {
                    function.blocks.iter().map(|block: &BasicBlock| Interval {
                        start: block.start,
                        end_exclusive: block.end_exclusive,
                        entry: function.entry,
                    })
                })
                .collect(),
        );
        let candidates = report
            .functions
            .iter()
            .enumerate()
            .map(|(position, function)| (function.entry, position))
            .collect();
        let tables = report
            .jump_tables
            .iter()
            .enumerate()
            .map(|(position, table)| (table.dispatch, position))
            .collect();
        let mut strings: BTreeMap<_, Vec<usize>> = BTreeMap::new();
        for (position, string) in report.strings.iter().enumerate() {
            strings.entry(string.address).or_default().push(position);
        }
        Self {
            references,
            by_destination,
            blocks,
            candidates,
            tables,
            strings,
        }
    }

    /// Bytes the lookups keep in memory beside their report.
    pub(super) fn retained_bytes(&self) -> u64 {
        let rows =
            size_of_val(self.references.as_slice()) + size_of_val(self.by_destination.as_slice());
        let positions = self
            .strings
            .values()
            .map(|positions| size_of_val(positions.as_slice()))
            .sum::<usize>();
        let keys = (self.candidates.len() + self.tables.len() + self.strings.len())
            * size_of::<(VirtualAddress, usize)>();
        (rows + positions + keys) as u64 + self.blocks.retained_bytes()
    }

    /// The blocks of every candidate.
    pub(super) const fn blocks(&self) -> &IntervalIndex {
        &self.blocks
    }

    /// Position in the report of the candidate at `entry`.
    pub(super) fn candidate(&self, entry: VirtualAddress) -> Option<usize> {
        self.candidates.get(&entry).copied()
    }

    /// Position in the report of the indexed table of `dispatch`.
    pub(super) fn table(&self, dispatch: VirtualAddress) -> Option<usize> {
        self.tables.get(&dispatch).copied()
    }

    /// Positions in the report of the strings at `address`.
    pub(super) fn strings_at(&self, address: VirtualAddress) -> &[usize] {
        self.strings.get(&address).map_or(&[], Vec::as_slice)
    }

    /// Rows whose source is `source`.
    pub(super) fn of_source(&self, source: VirtualAddress) -> &[ReportReference] {
        let start = self.references.partition_point(|row| row.source < source);
        let end = self.references.partition_point(|row| row.source <= source);
        self.references.get(start..end).unwrap_or_default()
    }

    /// Rows that reach `destination`, ordered by source.
    pub(super) fn to_destination(
        &self,
        destination: VirtualAddress,
    ) -> impl Iterator<Item = ReportReference> + '_ {
        let key = |position: &usize| {
            self.references
                .get(*position)
                .and_then(|row| row.destination)
        };
        let start = self
            .by_destination
            .partition_point(|position| key(position) < Some(destination));
        self.by_destination
            .iter()
            .skip(start)
            .take_while(move |position| key(position) == Some(destination))
            .filter_map(|&position| self.references.get(position).copied())
    }

    /// Entries of the candidates holding `address` in a block, in address order.
    pub(super) fn holding(&self, address: VirtualAddress) -> Vec<VirtualAddress> {
        let mut entries: Vec<_> = self
            .blocks
            .holding(address)
            .map(|block| block.entry)
            .collect();
        entries.sort_unstable();
        entries.dedup();
        entries
    }

    /// Starts of the blocks holding `address`, each once.
    pub(super) fn block_starts(&self, address: VirtualAddress) -> BTreeSet<VirtualAddress> {
        self.blocks
            .holding(address)
            .map(|block| block.start)
            .collect()
    }
}

/// The reference of one transfer, `None` for a fall-through or a transfer that names no place.
fn transfer(edge: &ControlFlowEdge) -> Option<(Option<VirtualAddress>, ReferenceKind)> {
    Some(match edge.kind {
        EdgeKind::Call => (edge.target, ReferenceKind::Call),
        EdgeKind::TailCall => (edge.target, ReferenceKind::TailCall),
        EdgeKind::Branch => (edge.target, ReferenceKind::Branch),
        EdgeKind::SwitchCase => (edge.target, ReferenceKind::SwitchCase),
        EdgeKind::IndirectCall => match edge.pointer_slot {
            Some(slot) => (Some(slot), ReferenceKind::CallThroughSlot),
            None => (None, ReferenceKind::UnresolvedCall),
        },
        EdgeKind::IndirectJump => match edge.pointer_slot {
            Some(slot) => (Some(slot), ReferenceKind::JumpThroughSlot),
            None => (None, ReferenceKind::UnresolvedJump),
        },
        EdgeKind::FarTransfer | EdgeKind::Unknown => (None, ReferenceKind::UnresolvedTransfer),
        EdgeKind::Fallthrough | EdgeKind::Return | EdgeKind::Interrupt | EdgeKind::Exception => {
            return None;
        }
    })
}

/// One row per source and destination, from the transfers, the address operands and the virtual table slots.
///
/// A dispatch whose table gives its cases is not also a jump with an unknown destination.
fn references(report: &StaticAnalysis) -> Vec<ReportReference> {
    let dispatches: BTreeSet<_> = report
        .references
        .iter()
        .filter(|edge| edge.kind == EdgeKind::SwitchCase)
        .map(|edge| edge.source)
        .collect();
    let mut rows: BTreeMap<_, (Option<ReferenceKind>, Option<ReferenceKind>)> = BTreeMap::new();
    for edge in &report.references {
        let Some((destination, kind)) = transfer(edge) else {
            continue;
        };
        if kind == ReferenceKind::UnresolvedJump && dispatches.contains(&edge.source) {
            continue;
        }
        rows.entry((edge.source, destination))
            .or_default()
            .0
            .get_or_insert(kind);
    }
    for data in &report.data_references {
        let kind = match data.kind {
            AddressOperandKind::Memory => ReferenceKind::DataMemory,
            AddressOperandKind::Immediate => ReferenceKind::DataImmediate,
        };
        rows.entry((data.source, Some(data.target)))
            .or_default()
            .1
            .get_or_insert(kind);
    }
    for method in report
        .virtual_tables
        .iter()
        .flat_map(|table| &table.methods)
    {
        rows.entry((method.slot, Some(method.target)))
            .or_default()
            .1
            .get_or_insert(ReferenceKind::TableSlot);
    }
    rows.into_iter()
        .map(
            |((source, destination), (transfer, data))| ReportReference {
                source,
                destination,
                transfer,
                data,
            },
        )
        .collect()
}
