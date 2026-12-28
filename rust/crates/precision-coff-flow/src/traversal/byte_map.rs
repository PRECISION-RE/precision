use object::SectionIndex;
use precision_coff::{
    CoffRelocationTarget, CoffRelocationTargetError, CoffSectionBacking, CoffSectionOffset,
};
use precision_decoder::SwitchInstruction;
use precision_pass_host::PassBudget;

use super::index_range::{admitted_index_count, index_register, single_predecessor};
use super::instruction_relocations::add_issue;
use crate::{
    CoffByteMapBound, CoffFieldDestination, CoffFlowEdgeKind, CoffFlowError, CoffFlowInstruction,
    CoffFlowIssue, CoffRelocatedField, CoffRootedByteMap, CoffRootedFlow, CoffTableUnresolved,
};

/// Records the byte table of a byte-index load whose displacement is one relocated absolute field.
///
/// The table address comes only from the relocation evaluation.
/// The bound is decided after the walk.
pub(super) fn record_byte_map(
    graph: &mut CoffRootedFlow<'_, '_, '_>,
    instruction: &mut CoffFlowInstruction<'_>,
    budget: &mut PassBudget<'_>,
) -> Result<(), CoffFlowError> {
    if !matches!(
        instruction.typed.switch_instruction(),
        Some(SwitchInstruction::ByteIndexLoad { .. })
    ) {
        return Ok(());
    }
    let [displacement] = instruction.relocations.as_slice() else {
        return Ok(());
    };
    if displacement.relocation_type() != object::pe::IMAGE_REL_I386_DIR32 {
        return Ok(());
    }
    let evaluated = graph.material.relocation_target(displacement, budget);
    let (section, start) = match evaluated {
        Ok(CoffRelocationTarget::SectionOffset { section, offset }) => (section, offset),
        Err(CoffRelocationTargetError::NonzeroSectionAddress { section, address }) => {
            return add_issue(
                &mut instruction.issues,
                CoffFlowIssue::UnresolvedTable {
                    cause: CoffTableUnresolved::NonzeroSectionAddress { section, address },
                },
                budget,
            );
        }
        Err(CoffRelocationTargetError::Read(source)) => return Err(CoffFlowError::from(source)),
        Ok(_) | Err(_) => return Ok(()),
    };
    let field = CoffRelocatedField::of(
        displacement,
        CoffFieldDestination::SectionOffset {
            section,
            offset: start,
        },
    );
    budget.charge::<CoffRootedByteMap>(0)?;
    graph.byte_maps.push(
        CoffRootedByteMap::builder()
            .from(instruction.offset)
            .displacement(field)
            .section(section)
            .start(start)
            .bound(CoffByteMapBound::Unbounded)
            .conflicts(Vec::new())
            .build(),
    );
    Ok(())
}

/// The bound of each byte map and its conflict with the dispatch table it feeds, at the walk fixpoint.
///
/// A byte map is bounded only by the guard range of its load.
/// Its largest byte plus one must equal the entry count of the dispatch table that its load feeds.
/// That table is found through the fallthrough edge of the dispatch.
pub(super) fn bind_byte_maps(
    graph: &mut CoffRootedFlow<'_, '_, '_>,
    budget: &mut PassBudget<'_>,
) -> Result<(), CoffFlowError> {
    let checks = {
        let view: &CoffRootedFlow<'_, '_, '_> = graph;
        let mut checks = Vec::new();
        for map in &view.byte_maps {
            checks.push(map_check(view, map, budget)?);
        }
        checks
    };
    for (map, check) in graph.byte_maps.iter_mut().zip(checks) {
        map.bound = check.bound;
        if let Some(issue) = check.conflict {
            map.conflicts.push(issue);
        }
    }
    Ok(())
}

/// The bound and the conflict of one byte map.
struct MapCheck {
    bound: CoffByteMapBound,
    conflict: Option<CoffFlowIssue>,
}

fn map_check(
    view: &CoffRootedFlow<'_, '_, '_>,
    map: &CoffRootedByteMap,
    budget: &mut PassBudget<'_>,
) -> Result<MapCheck, CoffFlowError> {
    let Some(range) = admitted_index_count(view, map.from).filter(|range| !range.descending) else {
        return Ok(MapCheck {
            bound: CoffByteMapBound::Unbounded,
            conflict: None,
        });
    };
    let count = range.count;
    let conflict = fed_table_conflict(view, map, count, budget)?;
    Ok(MapCheck {
        bound: CoffByteMapBound::Guard { count },
        conflict,
    })
}

/// The conflict between a guarded byte map and the dispatch table its load feeds, when there is one.
fn fed_table_conflict(
    view: &CoffRootedFlow<'_, '_, '_>,
    map: &CoffRootedByteMap,
    count: u64,
    budget: &mut PassBudget<'_>,
) -> Result<Option<CoffFlowIssue>, CoffFlowError> {
    let Some(destination) = byte_load_destination(view, map.from) else {
        return Ok(None);
    };
    let Some(table) = view.tables.iter().find(|table| {
        single_predecessor(&view.edges, table.from)
            == Some((map.from, CoffFlowEdgeKind::Fallthrough))
            && view.instructions.get(&table.from).and_then(index_register) == Some(destination)
    }) else {
        return Ok(None);
    };
    let Some(bytes) = section_bytes(view, map.section, budget)? else {
        return Ok(Some(CoffFlowIssue::ByteMapBeyondBacking { count }));
    };
    let start = usize::try_from(map.start.get()).unwrap_or(usize::MAX);
    let length = usize::try_from(count).unwrap_or(usize::MAX);
    let Some(window) = bytes.get(start..start.saturating_add(length)) else {
        return Ok(Some(CoffFlowIssue::ByteMapBeyondBacking { count }));
    };
    let Some(largest) = window.iter().max() else {
        return Ok(None);
    };
    let max_plus_one = u64::from(*largest) + 1;
    let entries = u64::from(table.segment.entry_count());
    Ok(
        (max_plus_one != entries).then_some(CoffFlowIssue::ByteMapEntryMismatch {
            max_plus_one,
            entries,
        }),
    )
}

/// The destination register of a byte-index load at `offset`.
fn byte_load_destination(
    view: &CoffRootedFlow<'_, '_, '_>,
    offset: CoffSectionOffset,
) -> Option<precision_decoder::X86Register32> {
    match view.instructions.get(&offset)?.typed.switch_instruction()? {
        SwitchInstruction::ByteIndexLoad { destination, .. } => Some(destination),
        _ => None,
    }
}

/// The original backing bytes of `section`, or `None` when the section has none.
fn section_bytes<'data>(
    view: &CoffRootedFlow<'_, 'data, '_>,
    section: SectionIndex,
    budget: &mut PassBudget<'_>,
) -> Result<Option<&'data [u8]>, CoffFlowError> {
    if section == view.section.index {
        return Ok(match view.section.backing {
            CoffSectionBacking::Backed { bytes, .. } => Some(bytes),
            CoffSectionBacking::Unbacked { .. } => None,
        });
    }
    let Some(other) = view.material.section(section, budget)? else {
        return Ok(None);
    };
    Ok(match other.backing {
        CoffSectionBacking::Backed { bytes, .. } => Some(bytes),
        CoffSectionBacking::Unbacked { .. } => None,
    })
}
