use std::collections::BTreeMap;

use object::{LittleEndian, SectionIndex};
use precision_coff::{CoffMaterial, CoffRelocationTarget, CoffSectionOffset, CoffSymbolDomain};
use precision_coff_flow::{CoffByteMapBound, CoffRootedFlow, CoffTableEndKind};
use precision_pass_host::PassBudget;

use crate::classification::is_address_reference;
use crate::constants::DEBUG_SECTION_PREFIX;
use crate::{CoffExtentCause, CoffExtentError};

/// A span that the walk reads through a dispatch or a guarded byte load, with the instruction that reads it.
struct TableRead {
    /// Section offset of the reading instruction.
    from: u64,
    /// Byte length of the reading instruction.
    instruction_length: u64,
    /// Original one-based section that holds the span.
    section: SectionIndex,
    /// Section offset of the first byte of the span.
    start: u64,
    /// Section offset just past the last byte of the span.
    end: u64,
    /// Whether the span lies in a writable section.
    writable: bool,
}

/// Address references from other sections into the writable tables that the walk reads.
///
/// The read of the walk itself is not a rewrite and is excluded.
/// Debug sections never hold code addresses, so their references are excluded too.
/// Each cause is a lower bound: it reports a table that may change, and refuses nothing.
pub(super) fn mutable_table_causes(
    material: &CoffMaterial<'_>,
    flow: &CoffRootedFlow<'_, '_, '_>,
    budget: &mut PassBudget<'_>,
) -> Result<Vec<CoffExtentCause>, CoffExtentError> {
    let mut causes = foreign_field_causes(flow);
    let writable_reads = writable_table_reads(material, flow, budget)?;
    if writable_reads.is_empty() {
        return Ok(causes);
    }
    push_external_covering_causes(material, &writable_reads, budget, &mut causes)?;
    push_dispatch_reference_causes(material, flow, &writable_reads, budget, &mut causes)?;
    Ok(causes)
}

/// The table reads of the walk that lie in a writable section: dispatch tables and guarded byte maps.
fn writable_table_reads(
    material: &CoffMaterial<'_>,
    flow: &CoffRootedFlow<'_, '_, '_>,
    budget: &mut PassBudget<'_>,
) -> Result<Vec<TableRead>, CoffExtentError> {
    let mut reads = Vec::new();
    for table in &flow.tables {
        let from = table.from;
        let segment = &table.segment;
        reads.push(TableRead {
            from: u64::from(from.get()),
            instruction_length: instruction_length(flow, from),
            section: segment.section,
            start: u64::from(segment.start.get()),
            end: u64::from(segment.end.get()),
            writable: false,
        });
    }
    for map in &flow.byte_maps {
        if let CoffByteMapBound::Guard { count } = map.bound {
            let start = u64::from(map.start.get());
            reads.push(TableRead {
                from: u64::from(map.from.get()),
                instruction_length: instruction_length(flow, map.from),
                section: map.section,
                start,
                end: start.saturating_add(count),
                writable: false,
            });
        }
    }
    let mut writable_reads = Vec::new();
    for mut read in reads {
        let Some(section) = material.section(read.section, budget)? else {
            continue;
        };
        read.writable = section
            .header
            .characteristics
            .get(LittleEndian)
            .contains(object::pe::IMAGE_SCN_MEM_WRITE);
        if read.writable {
            writable_reads.push(read);
        }
    }
    Ok(writable_reads)
}

/// A writable table read whose covering symbol is external, which another object may rewrite.
fn push_external_covering_causes(
    material: &CoffMaterial<'_>,
    writable_reads: &[TableRead],
    budget: &mut PassBudget<'_>,
    causes: &mut Vec<CoffExtentCause>,
) -> Result<(), CoffExtentError> {
    let labels = defined_storage(material, budget)?;
    for read in writable_reads {
        let start = u32::try_from(read.start).unwrap_or(u32::MAX);
        if covering_is_external(&labels, read.section, start) {
            let cause = CoffExtentCause::ExternalCoveringSymbol {
                section: read.section,
                table: CoffSectionOffset::new(start),
            };
            if !causes.contains(&cause) {
                causes.push(cause);
            }
        }
    }
    Ok(())
}

/// The non-debug address references that name a writable table read, other than the walk's own reads.
fn push_dispatch_reference_causes(
    material: &CoffMaterial<'_>,
    flow: &CoffRootedFlow<'_, '_, '_>,
    writable_reads: &[TableRead],
    budget: &mut PassBudget<'_>,
    causes: &mut Vec<CoffExtentCause>,
) -> Result<(), CoffExtentError> {
    let section_count = material.section_headers().map_or(0, <[_]>::len);
    for index in 1..=section_count {
        let source_index = SectionIndex(index);
        let Some(source) = material.section(source_index, budget)? else {
            continue;
        };
        if source.name.starts_with(DEBUG_SECTION_PREFIX) {
            continue;
        }
        for record in material.section_relocations(source_index, budget)? {
            if !is_address_reference(&record) {
                continue;
            }
            let (section, offset) = match material.relocation_target(&record, budget) {
                Ok(CoffRelocationTarget::SectionOffset { section, offset }) => (section, offset),
                Err(precision_coff::CoffRelocationTargetError::Read(source_error)) => {
                    return Err(CoffExtentError::Source(source_error));
                }
                Ok(_) | Err(_) => continue,
            };
            let field = u64::from(record.raw.virtual_address.get(LittleEndian));
            for read in writable_reads {
                if section != read.section
                    || !(read.start..read.end).contains(&u64::from(offset.get()))
                {
                    continue;
                }
                let reads_here = source_index == flow.section.index
                    && (read.from..read.from + read.instruction_length).contains(&field);
                if reads_here {
                    continue;
                }
                let cause = CoffExtentCause::MutableDispatchTable {
                    source: source_index,
                    ordinal: record.ordinal,
                    section: read.section,
                    table: CoffSectionOffset::new(u32::try_from(read.start).unwrap_or(u32::MAX)),
                };
                if !causes.contains(&cause) {
                    causes.push(cause);
                }
            }
        }
    }
    Ok(())
}

/// The dispatch tables whose end is a four-byte field of another relocation type, which are not complete.
fn foreign_field_causes(flow: &CoffRootedFlow<'_, '_, '_>) -> Vec<CoffExtentCause> {
    flow.tables
        .iter()
        .filter(|table| table.segment.end_kind == CoffTableEndKind::ForeignField)
        .map(|table| CoffExtentCause::ForeignFieldTableEnd {
            section: table.segment.section,
            table: table.segment.start,
        })
        .collect()
}

/// Whether each defined symbol value of each section is external, keyed by section number and value.
///
/// Several symbols at one value are external when any of them is.
fn defined_storage(
    material: &CoffMaterial<'_>,
    budget: &mut PassBudget<'_>,
) -> Result<BTreeMap<(usize, u32), bool>, CoffExtentError> {
    let mut labels = BTreeMap::new();
    let Some(mut symbols) = material.symbols() else {
        return Ok(labels);
    };
    while let Some(symbol) = symbols.next_record(budget)? {
        if let CoffSymbolDomain::Section(section) =
            CoffSymbolDomain::classify(symbol.section_number, symbol.value)
        {
            let external = symbol.storage_class == object::pe::IMAGE_SYM_CLASS_EXTERNAL;
            let is_external: &mut bool = labels.entry((section.0, symbol.value)).or_insert(false);
            *is_external |= external;
        }
    }
    Ok(labels)
}

/// Whether the defined symbol that covers `start` in `section` is external: the greatest value at or before it.
fn covering_is_external(
    labels: &BTreeMap<(usize, u32), bool>,
    section: SectionIndex,
    start: u32,
) -> bool {
    labels
        .range((section.0, u32::MIN)..=(section.0, start))
        .next_back()
        .is_some_and(|(_, external)| *external)
}

/// Byte length of the walked instruction at `offset`, or zero when the walk did not decode it.
fn instruction_length(flow: &CoffRootedFlow<'_, '_, '_>, offset: CoffSectionOffset) -> u64 {
    flow.instructions.get(&offset).map_or(0, |instruction| {
        u64::try_from(instruction.bytes.len()).unwrap_or(u64::MAX)
    })
}
