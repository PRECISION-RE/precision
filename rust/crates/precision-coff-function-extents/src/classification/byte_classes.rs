use object::SectionIndex;
use precision_coff::CoffSectionOffset;
use precision_coff_flow::{CoffByteMapBound, CoffRootedFlow};

use crate::{CoffByteClass, CoffByteClassRange, CoffTableEvidence};

/// Byte ranges of one walk within its own section, grouped by the class they carry.
#[derive(Clone, Debug, Default)]
pub(crate) struct WalkRanges {
    /// Reached instructions, as section offset and byte length.
    instructions: Vec<(u64, u64)>,
    /// Dispatch table segments that the walk followed, as start offset and byte length.
    tables: Vec<(u64, u64)>,
    /// Byte-index tables bounded by a guard, as start offset and byte length.
    byte_tables: Vec<(u64, u64)>,
}

impl WalkRanges {
    /// The reached instructions of the walk, as section offset and byte length.
    pub(crate) fn instructions(&self) -> &[(u64, u64)] {
        &self.instructions
    }

    /// The dispatch table segments that the walk followed, as section offset and byte length.
    pub(crate) fn tables(&self) -> &[(u64, u64)] {
        &self.tables
    }

    /// The guarded byte-index tables that the walk resolved, as section offset and byte length.
    pub(crate) fn byte_tables(&self) -> &[(u64, u64)] {
        &self.byte_tables
    }

    /// The dispatch tables and guarded byte maps that the walk resolved, as section offset and byte length.
    pub(crate) fn resolved_tables(&self) -> impl Iterator<Item = (u64, u64)> + '_ {
        self.tables.iter().chain(self.byte_tables.iter()).copied()
    }
}

/// The byte ranges of a walk that lie in `section`.
pub(crate) fn walk_ranges(flow: &CoffRootedFlow<'_, '_, '_>, section: SectionIndex) -> WalkRanges {
    let instructions = flow
        .instructions
        .iter()
        .map(|(offset, instruction)| {
            (
                u64::from(offset.get()),
                u64::try_from(instruction.bytes.len()).unwrap_or(u64::MAX),
            )
        })
        .collect();
    let tables = flow
        .tables
        .iter()
        .filter(|table| table.segment.section == section)
        .map(|table| {
            let start = u64::from(table.segment.start.get());
            let end = u64::from(table.segment.end.get());
            (start, end.saturating_sub(start))
        })
        .collect();
    let byte_tables = flow
        .byte_maps
        .iter()
        .filter(|map| map.section == section)
        .filter_map(|map| match map.bound {
            CoffByteMapBound::Guard { count } => Some((u64::from(map.start.get()), count)),
            CoffByteMapBound::Unbounded => None,
        })
        .collect();
    WalkRanges {
        instructions,
        tables,
        byte_tables,
    }
}

/// The class of every byte of `contribution`, as runs: exception entries and tables outrank instructions.
///
/// Bytes that no range claims take the class `CoffByteClass::Unclaimed`.
/// The runs cover the contribution exactly once, in order.
pub(crate) fn classify(
    contribution: (u64, u64),
    exception_ranges: &[(CoffSectionOffset, u64)],
    walk: &WalkRanges,
    data_references: &[u64],
    unclaimed: CoffByteClass,
) -> Vec<CoffByteClassRange> {
    let (base, end) = contribution;
    let length = usize::try_from(end.saturating_sub(base)).unwrap_or(usize::MAX);
    let mut classes: Vec<Option<CoffByteClass>> = vec![None; length];
    paint(
        &mut classes,
        base,
        &walk.instructions,
        CoffByteClass::Instruction,
    );
    let exceptions: Vec<(u64, u64)> = exception_ranges
        .iter()
        .map(|(offset, length)| (u64::from(offset.get()), *length))
        .collect();
    paint(
        &mut classes,
        base,
        &exceptions,
        CoffByteClass::ExceptionEntry,
    );
    paint(&mut classes, base, &walk.tables, CoffByteClass::Table);
    paint(
        &mut classes,
        base,
        &walk.byte_tables,
        CoffByteClass::ByteTable,
    );
    paint_data_references(&mut classes, base, data_references);
    let resolved: Vec<CoffByteClass> = classes
        .iter()
        .map(|slot| slot.unwrap_or(unclaimed))
        .collect();
    runs(&resolved, base)
}

/// Marks each target of an unreached address reference that no other class has claimed.
pub(crate) fn paint_data_references(
    classes: &mut [Option<CoffByteClass>],
    base: u64,
    targets: &[u64],
) {
    for &target in targets {
        let Some(index) = target
            .checked_sub(base)
            .and_then(|index| usize::try_from(index).ok())
        else {
            continue;
        };
        if let Some(slot) = classes.get_mut(index).filter(|slot| slot.is_none()) {
            *slot = Some(CoffByteClass::DataReference);
        }
    }
}

/// Sets the class of every byte of each range that lies inside the painted slice.
pub(crate) fn paint(
    classes: &mut [Option<CoffByteClass>],
    base: u64,
    ranges: &[(u64, u64)],
    class: CoffByteClass,
) {
    let limit = base.saturating_add(u64::try_from(classes.len()).unwrap_or(u64::MAX));
    for &(start, length) in ranges {
        let from = start.max(base);
        let to = start.saturating_add(length).min(limit);
        for offset in from..to {
            let index = usize::try_from(offset - base).unwrap_or(usize::MAX);
            if let Some(slot) = classes.get_mut(index) {
                *slot = Some(class);
            }
        }
    }
}

/// Merges equal adjacent classes into runs, from the section offset `base`.
pub(crate) fn runs(classes: &[CoffByteClass], base: u64) -> Vec<CoffByteClassRange> {
    let mut runs: Vec<CoffByteClassRange> = Vec::new();
    for (index, class) in classes.iter().enumerate() {
        match runs.last_mut() {
            Some(run) if run.class == *class => run.length += 1,
            _ => {
                let offset = base + u64::try_from(index).unwrap_or(u64::MAX);
                runs.push(CoffByteClassRange {
                    start: CoffSectionOffset::new(u32::try_from(offset).unwrap_or(u32::MAX)),
                    length: 1,
                    class: *class,
                });
            }
        }
    }
    runs
}

/// The dispatch tables that a walk resolved, in any section, each with the entries it followed.
pub(crate) fn table_evidence(flow: &CoffRootedFlow<'_, '_, '_>) -> Vec<CoffTableEvidence> {
    flow.tables
        .iter()
        .map(|table| {
            let start = table.segment.start;
            let end = table.segment.end.get();
            CoffTableEvidence {
                section: table.segment.section,
                start,
                length: u64::from(end.saturating_sub(start.get())),
                entries: u64::try_from(table.segment.entry_offsets().count()).unwrap_or(u64::MAX),
            }
        })
        .collect()
}

/// The section offsets that a walk claims as table data.
///
/// These are every entry of its dispatch tables and the start of its byte-index tables.
/// An address reference to one of them names claimed data, not an unreached code target.
pub(crate) fn claimed_offsets(
    flow: &CoffRootedFlow<'_, '_, '_>,
    section: SectionIndex,
) -> Vec<CoffSectionOffset> {
    let mut offsets = Vec::new();
    for table in &flow.tables {
        if table.segment.section == section {
            offsets.extend(table.segment.entry_offsets());
        }
    }
    for map in &flow.byte_maps {
        if map.section == section {
            offsets.push(map.start);
        }
    }
    offsets
}
