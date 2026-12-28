use std::collections::BTreeSet;
use std::collections::btree_map::{BTreeMap, Entry};

use object::SectionIndex;
use precision_coff::{
    CoffMaterial, CoffRelocationRecord, CoffRelocationTarget, CoffRelocationTargetError,
    CoffSectionBacking, CoffSectionOffset, CoffSymbolDomain,
};
use precision_decoder::SwitchInstruction;
use precision_pass_host::PassBudget;

use super::index_range::{AdmittedRange, admitted_index_count};
use super::walk_coff_section::retain_edge;
use crate::{
    CoffFieldDestination, CoffFlowEdgeKind, CoffFlowError, CoffFlowExit, CoffFlowExitDestination,
    CoffFlowInstruction, CoffFlowIssue, CoffRelocatedField, CoffRootedFlow, CoffRootedTable,
    CoffTableBound, CoffTableEndKind, CoffTableLayout, CoffTableSegment, CoffTableUnresolved,
};

/// What a dispatch jump resolved to, when its displacement is one absolute field of an original section.
pub(super) enum DispatchOutcome {
    /// Not a dispatch through one relocated absolute field.
    NotDispatch,
    /// The table entries were followed, or recorded as exits.
    Followed,
    /// The table could not be bounded, with the typed cause.
    Refused(CoffTableUnresolved),
}

/// Where one table entry leads, evaluated before any entry is followed.
enum EntryTarget {
    /// A destination in the walked section, followed as a table edge.
    Walked(CoffSectionOffset),
    /// A destination outside the walked section, recorded as an exit with its relocation ordinal.
    Exit {
        ordinal: usize,
        destination: CoffFlowExitDestination,
    },
}

/// One evaluated table entry: its relocated field and where the walk takes it.
struct TableSlot {
    field: CoffRelocatedField,
    target: EntryTarget,
}

/// Layout of one section that holds a dispatch table.
struct SectionTables<'data> {
    layout: CoffTableLayout<'data>,
}

/// Table state of one walk: each table section is read at most once, and its refusal is kept.
#[derive(Default)]
pub(super) struct DispatchState<'data> {
    sections: BTreeMap<usize, Result<SectionTables<'data>, CoffTableUnresolved>>,
    /// Index counts that the bounds of an earlier traversal admitted, by dispatch offset.
    range_hints: BTreeMap<CoffSectionOffset, u64>,
}

impl<'data> DispatchState<'data> {
    /// The state of a traversal whose dispatch tables are cut to the index counts that `range_hints` admit.
    pub(super) fn with_range_hints(range_hints: BTreeMap<CoffSectionOffset, u64>) -> Self {
        Self {
            sections: BTreeMap::new(),
            range_hints,
        }
    }

    /// The tables of `section`, read on first use and shared by every dispatch of this walk.
    fn section_tables(
        &mut self,
        material: &CoffMaterial<'data>,
        section: SectionIndex,
        budget: &mut PassBudget<'_>,
    ) -> Result<&mut Result<SectionTables<'data>, CoffTableUnresolved>, CoffFlowError> {
        match self.sections.entry(section.0) {
            Entry::Occupied(entry) => Ok(entry.into_mut()),
            Entry::Vacant(entry) => {
                let tables = read_section_tables(material, section, budget)?;
                Ok(entry.insert(tables))
            }
        }
    }
}

/// Reads the layout and relocation index of one section, or its typed refusal when it is unbacked.
fn read_section_tables<'data>(
    material: &CoffMaterial<'data>,
    section_index: SectionIndex,
    budget: &mut PassBudget<'_>,
) -> Result<Result<SectionTables<'data>, CoffTableUnresolved>, CoffFlowError> {
    let section = material
        .section(section_index, budget)?
        .ok_or(CoffFlowError::NoSection)?;
    if matches!(section.backing, CoffSectionBacking::Unbacked { .. }) {
        return Ok(Err(CoffTableUnresolved::UnbackedSection));
    }
    let records = material.section_relocations(section_index, budget)?;
    let layout = CoffTableLayout::from_records(material, &section, &records, budget)?;
    Ok(Ok(SectionTables { layout }))
}

/// Follows the table of a dispatch jump whose displacement is its one relocated absolute field.
///
/// The table address comes only from the relocation evaluation, never from the stored displacement.
/// Every entry is evaluated before any is followed, so a refused entry leaves no shorter table behind.
pub(super) fn expand_dispatch<'data>(
    graph: &mut CoffRootedFlow<'_, 'data, '_>,
    instruction: &mut CoffFlowInstruction<'_>,
    dispatch: &mut DispatchState<'data>,
    queue: &mut BTreeSet<CoffSectionOffset>,
    budget: &mut PassBudget<'_>,
) -> Result<DispatchOutcome, CoffFlowError> {
    if !matches!(
        instruction.typed.switch_instruction(),
        Some(SwitchInstruction::Dispatch { .. })
    ) {
        return Ok(DispatchOutcome::NotDispatch);
    }
    let [displacement] = instruction.relocations.as_slice() else {
        return Ok(DispatchOutcome::NotDispatch);
    };
    if displacement.relocation_type() != object::pe::IMAGE_REL_I386_DIR32 {
        return Ok(DispatchOutcome::NotDispatch);
    }
    let (table_section, offset) = match graph.material.relocation_target(displacement, budget) {
        Ok(CoffRelocationTarget::SectionOffset { section, offset }) => (section, offset),
        Err(CoffRelocationTargetError::NonzeroSectionAddress { section, address }) => {
            return Ok(DispatchOutcome::Refused(
                CoffTableUnresolved::NonzeroSectionAddress { section, address },
            ));
        }
        Err(CoffRelocationTargetError::Read(source)) => return Err(CoffFlowError::from(source)),
        Ok(_) | Err(_) => return Ok(DispatchOutcome::NotDispatch),
    };
    let field = CoffRelocatedField::of(
        displacement,
        CoffFieldDestination::SectionOffset {
            section: table_section,
            offset,
        },
    );
    let range_hint = dispatch.range_hints.get(&instruction.offset).copied();
    let symbol_value = section_symbol_offset(graph, displacement, table_section, budget)?;
    let tables = match dispatch.section_tables(graph.material, table_section, budget)? {
        Ok(tables) => tables,
        Err(cause) => return Ok(DispatchOutcome::Refused(*cause)),
    };
    let segment = match tables.layout.segment(offset, symbol_value) {
        Ok(segment) => segment,
        Err(cause) => return Ok(DispatchOutcome::Refused(cause)),
    };
    let segment = match range_hint {
        Some(count) => segment.bounded_by_range(count),
        None => segment,
    };
    let slots = match entry_targets(graph, &tables.layout, segment, budget)? {
        Ok(slots) => slots,
        Err(cause) => return Ok(DispatchOutcome::Refused(cause)),
    };
    budget.charge::<CoffRootedTable>(0)?;
    graph.tables.push(
        CoffRootedTable::builder()
            .from(instruction.offset)
            .displacement(field)
            .segment(segment)
            .slots(slots.iter().map(|slot| slot.field).collect())
            .conflicts(Vec::new())
            .bound(CoffTableBound::RelocationBoundedOnly)
            .build(),
    );
    for slot in slots {
        match slot.target {
            EntryTarget::Walked(destination) => retain_edge(
                graph,
                instruction,
                u64::from(destination.get()),
                CoffFlowEdgeKind::TableEntry,
                queue,
                budget,
            )?,
            EntryTarget::Exit {
                ordinal,
                destination,
            } => push_exit(graph, instruction, ordinal, destination, budget)?,
        }
    }
    Ok(DispatchOutcome::Followed)
}

/// Bounds each dispatch table by the index range of its predecessor path, at the walk fixpoint.
///
/// A typed range whose index values leave the segment is recorded as a conflict of that table.
/// A table outside executable code that has neither a typed range nor a label end is an unbounded data table.
pub(super) fn bound_tables(graph: &mut CoffRootedFlow<'_, '_, '_>) {
    let ranges: Vec<Option<AdmittedRange>> = {
        let view: &CoffRootedFlow<'_, '_, '_> = graph;
        view.tables
            .iter()
            .map(|table| admitted_index_count(view, table.from))
            .collect()
    };
    for (table, range) in graph.tables.iter_mut().zip(ranges) {
        match range {
            Some(AdmittedRange {
                count,
                descending: false,
            }) => {
                table.bound = CoffTableBound::Range { count };
                if !table.segment.admits_index_count(count) {
                    table
                        .conflicts
                        .push(CoffFlowIssue::TableIndexOutsideSegment { count });
                }
            }
            Some(AdmittedRange {
                count,
                descending: true,
            }) => {
                table.bound = CoffTableBound::NegatedRange { count };
                if !table.segment.admits_negated_count(count) {
                    table
                        .conflicts
                        .push(CoffFlowIssue::TableIndexOutsideSegment { count });
                }
            }
            None if is_unbounded_data_table(&table.segment) => {
                table.conflicts.push(CoffFlowIssue::UnresolvedTable {
                    cause: CoffTableUnresolved::UnboundedDataTable,
                });
            }
            None => {}
        }
    }
}

/// Whether a table outside executable code is ended only by the run end or the section end.
fn is_unbounded_data_table(segment: &CoffTableSegment) -> bool {
    !segment.executable
        && matches!(
            segment.end_kind,
            CoffTableEndKind::RunEnd | CoffTableEndKind::SectionEnd
        )
}

/// Records every reached instruction that overlaps a table segment, at the walk fixpoint.
pub(super) fn mark_table_conflicts(graph: &mut CoffRootedFlow<'_, '_, '_>) {
    let walked = graph.section.index;
    let instructions = &graph.instructions;
    for table in &mut graph.tables {
        if table.segment.section != walked {
            continue;
        }
        let start = u64::from(table.segment.start.get());
        let end = u64::from(table.segment.end.get());
        for (owner, instruction) in instructions {
            let owner_start = u64::from(owner.get());
            let owner_end = owner_start + u64::from(instruction.typed.length().get());
            if owner_start < end && owner_end > start {
                table
                    .conflicts
                    .push(CoffFlowIssue::TableEntryInsideInstruction { owner: *owner });
            }
        }
    }
}

/// Section offset of the primary symbol of a relocation, when that symbol lies in `section`.
fn section_symbol_offset(
    graph: &CoffRootedFlow<'_, '_, '_>,
    relocation: &CoffRelocationRecord<'_>,
    section: SectionIndex,
    budget: &mut PassBudget<'_>,
) -> Result<Option<CoffSectionOffset>, CoffFlowError> {
    let Some(symbol) = graph.material.symbol(relocation.symbol_index(), budget)? else {
        return Ok(None);
    };
    Ok(
        match CoffSymbolDomain::classify(symbol.section_number, symbol.value) {
            CoffSymbolDomain::Section(symbol_section) if symbol_section == section => {
                Some(CoffSectionOffset::new(symbol.value))
            }
            _ => None,
        },
    )
}

/// Evaluates every entry field of a segment, or the typed cause that refuses the whole table.
fn entry_targets(
    graph: &CoffRootedFlow<'_, '_, '_>,
    layout: &CoffTableLayout<'_>,
    segment: CoffTableSegment,
    budget: &mut PassBudget<'_>,
) -> Result<Result<Vec<TableSlot>, CoffTableUnresolved>, CoffFlowError> {
    let mut slots = Vec::new();
    for entry in layout.entry_records(&segment) {
        let (destination, target) = match graph.material.relocation_target(&entry, budget) {
            Ok(CoffRelocationTarget::SectionOffset { section, offset })
                if section == graph.section.index =>
            {
                (
                    CoffFieldDestination::SectionOffset { section, offset },
                    EntryTarget::Walked(offset),
                )
            }
            Ok(CoffRelocationTarget::SectionOffset { section, offset }) => (
                CoffFieldDestination::SectionOffset { section, offset },
                EntryTarget::Exit {
                    ordinal: entry.ordinal,
                    destination: CoffFlowExitDestination::SectionOffset { section, offset },
                },
            ),
            Err(CoffRelocationTargetError::NonzeroSectionAddress { section, address }) => {
                return Ok(Err(CoffTableUnresolved::NonzeroSectionAddress {
                    section,
                    address,
                }));
            }
            Err(CoffRelocationTargetError::Read(source)) => {
                return Err(CoffFlowError::from(source));
            }
            Err(CoffRelocationTargetError::UndefinedSymbol { .. }) => (
                CoffFieldDestination::External,
                EntryTarget::Exit {
                    ordinal: entry.ordinal,
                    destination: CoffFlowExitDestination::External,
                },
            ),
            Ok(_) | Err(_) => (
                CoffFieldDestination::Unresolved,
                EntryTarget::Exit {
                    ordinal: entry.ordinal,
                    destination: CoffFlowExitDestination::Unresolved,
                },
            ),
        };
        slots.push(TableSlot {
            field: CoffRelocatedField::of(&entry, destination),
            target,
        });
    }
    Ok(Ok(slots))
}

/// Records a table entry that leaves the walked section with its relocation ordinal.
fn push_exit(
    graph: &mut CoffRootedFlow<'_, '_, '_>,
    instruction: &CoffFlowInstruction<'_>,
    ordinal: usize,
    destination: CoffFlowExitDestination,
    budget: &mut PassBudget<'_>,
) -> Result<(), CoffFlowError> {
    budget.charge::<CoffFlowExit>(0)?;
    graph.exits.push(
        CoffFlowExit::builder()
            .from(instruction.offset)
            .ordinal(ordinal)
            .kind(CoffFlowEdgeKind::TableEntry)
            .destination(destination)
            .build(),
    );
    Ok(())
}
