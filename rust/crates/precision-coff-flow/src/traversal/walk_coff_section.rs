use std::collections::{BTreeMap, BTreeSet};

use object::{LittleEndian, SectionIndex};
use precision_binary_model::VirtualAddress;
use precision_coff::{
    CoffMaterial, CoffRelocationField, CoffRelocationIndex, CoffSection, CoffSectionBacking,
    CoffSectionOffset,
};
use precision_decoder::{ControlFlow, Decoder};
use precision_pass_host::{PassBudget, enqueue_once};

use super::byte_map::{bind_byte_maps, record_byte_map};
use super::dispatch_table::{
    DispatchOutcome, DispatchState, bound_tables, expand_dispatch, mark_table_conflicts,
};
use super::instruction_relocations::{add_issue, collect_instruction_relocations, field_start};
use super::relocated_destination::{RelocatedDestination, relocated_destination};
use crate::{
    CoffCrossRootEntry, CoffFlowEdge, CoffFlowEdgeKind, CoffFlowError, CoffFlowExit,
    CoffFlowExitDestination, CoffFlowInstruction, CoffFlowIssue, CoffRootedFlow, CoffTableBound,
};

/// Traverse original executable source bytes reachable from one section-relative entry and from its extra entries.
///
/// Calls retain separate relations; relocated targets are never followed as placeholder addresses.
///
/// # Errors
/// Original source admission or cumulative pass refusal; destination failures remain in the graph.
#[bon::builder]
pub fn walk_coff_section<'source, 'data, 'decoder>(
    material: &'source CoffMaterial<'data>,
    decoder: &'decoder dyn Decoder,
    section: SectionIndex,
    entry: CoffSectionOffset,
    #[builder(default)] stops: BTreeSet<CoffSectionOffset>,
    #[builder(default)] extra_entries: BTreeSet<CoffSectionOffset>,
    budget: &mut PassBudget<'_>,
) -> Result<CoffRootedFlow<'source, 'data, 'decoder>, CoffFlowError> {
    budget.checkpoint()?;
    if material.machine() != object::pe::IMAGE_FILE_MACHINE_I386 {
        return Err(CoffFlowError::Machine {
            machine: material.machine(),
        });
    }
    let section = material
        .section(section, budget)?
        .ok_or(CoffFlowError::NoSection)?;
    if !section
        .header
        .characteristics
        .get(LittleEndian)
        .contains(object::pe::IMAGE_SCN_MEM_EXECUTE)
    {
        return Err(CoffFlowError::NonExecutable {
            section: section.index,
        });
    }
    if matches!(section.backing, CoffSectionBacking::Unbacked { .. }) {
        return Err(CoffFlowError::UnbackedSection {
            section: section.index,
        });
    }
    let plan = PassPlan {
        entry,
        stops,
        extra_entries,
        hints: BTreeMap::new(),
    };
    let first = traverse_pass(material, decoder, section, plan.clone(), budget)?;
    let hints = range_hints(&first);
    if hints.is_empty() {
        return Ok(first);
    }
    traverse_pass(
        material,
        decoder,
        section,
        PassPlan { hints, ..plan },
        budget,
    )
}

/// The inputs of one traversal of a section.
#[derive(Clone)]
struct PassPlan {
    /// Section offset where the walk begins.
    entry: CoffSectionOffset,
    /// Offsets where the walk stops, each the entry of another root.
    stops: BTreeSet<CoffSectionOffset>,
    /// Further entries of the same owner.
    extra_entries: BTreeSet<CoffSectionOffset>,
    /// Index counts that bound the dispatch tables, by dispatch offset.
    hints: BTreeMap<CoffSectionOffset, u64>,
}

/// The index counts that the bounds of a traversal shorten its tables to.
///
/// A dispatch whose range admits fewer entries than its table holds is shortened to that count.
fn range_hints(graph: &CoffRootedFlow<'_, '_, '_>) -> BTreeMap<CoffSectionOffset, u64> {
    graph
        .tables
        .iter()
        .filter_map(|table| match table.bound {
            CoffTableBound::Range { count } if count < u64::from(table.segment.entry_count()) => {
                Some((table.from, count))
            }
            CoffTableBound::Range { .. }
            | CoffTableBound::NegatedRange { .. }
            | CoffTableBound::RelocationBoundedOnly => None,
        })
        .collect()
}

/// One traversal of the section, under its plan.
fn traverse_pass<'source, 'data, 'decoder>(
    material: &'source CoffMaterial<'data>,
    decoder: &'decoder dyn Decoder,
    section: CoffSection<'data>,
    plan: PassPlan,
    budget: &mut PassBudget<'_>,
) -> Result<CoffRootedFlow<'source, 'data, 'decoder>, CoffFlowError> {
    let mut source_relocations = material.section_relocations(section.index, budget)?;
    source_relocations.sort_by_key(field_start);
    budget.charge_storage::<CoffRootedFlow<'source, 'data, 'decoder>>(0)?;
    let mut graph = CoffRootedFlow::builder()
        .material(material)
        .decoder(decoder)
        .section(section)
        .entry(plan.entry)
        .instructions(BTreeMap::new())
        .attempted(BTreeSet::new())
        .edges(Vec::new())
        .refused(BTreeMap::new())
        .source_relocations(source_relocations)
        .stops(plan.stops)
        .cross_root_entries(Vec::new())
        .exits(Vec::new())
        .tables(Vec::new())
        .byte_maps(Vec::new())
        .build();
    traverse(&mut graph, plan.extra_entries, plan.hints, budget)?;
    Ok(graph)
}

fn traverse(
    graph: &mut CoffRootedFlow<'_, '_, '_>,
    extra_entries: BTreeSet<CoffSectionOffset>,
    hints: BTreeMap<CoffSectionOffset, u64>,
    budget: &mut PassBudget<'_>,
) -> Result<(), CoffFlowError> {
    let mut queue = BTreeSet::new();
    for entry in std::iter::once(graph.entry).chain(extra_entries) {
        enqueue_once()
            .queue(&mut queue)
            .attempted(&graph.attempted)
            .address(entry)
            .budget(budget)
            .call()?;
    }
    let unknown_width = graph.source_relocations.iter().find_map(|record| {
        matches!(record.field, CoffRelocationField::Unsupported { .. }).then_some(record.ordinal)
    });
    let relocation_index = CoffRelocationIndex::new(&graph.source_relocations);
    let mut dispatch = DispatchState::with_range_hints(hints);
    while let Some(offset) = queue.pop_first() {
        budget.checkpoint()?;
        budget.charge_storage::<CoffSectionOffset>(0)?;
        graph.attempted.insert(offset);
        if let Some(ordinal) = unknown_width {
            refuse(
                graph,
                offset,
                CoffFlowIssue::UnknownRelocationWidth { ordinal },
                budget,
            )?;
            break;
        }
        if let Some((owner, instruction)) = graph.instructions.range(..offset).next_back()
            && u64::from(owner.get()) + u64::from(instruction.typed.length().get())
                > u64::from(offset.get())
        {
            refuse(
                graph,
                offset,
                CoffFlowIssue::InstructionInterior {
                    target: offset,
                    owner: *owner,
                },
                budget,
            )?;
            continue;
        }
        let instruction = match decode_instruction(graph, offset, &relocation_index, budget)? {
            Ok(instruction) => instruction,
            Err(issue) => {
                refuse(graph, offset, issue, budget)?;
                continue;
            }
        };
        let mut instruction = instruction;
        expand(graph, &mut instruction, &mut dispatch, &mut queue, budget)?;
        budget.charge::<CoffFlowInstruction<'_>>(0)?;
        graph.instructions.insert(offset, instruction);
    }
    bound_tables(graph);
    bind_byte_maps(graph, budget)?;
    mark_table_conflicts(graph);
    Ok(())
}

fn decode_instruction<'data>(
    graph: &CoffRootedFlow<'_, 'data, '_>,
    offset: CoffSectionOffset,
    index: &CoffRelocationIndex<'data>,
    budget: &mut PassBudget<'_>,
) -> Result<Result<CoffFlowInstruction<'data>, CoffFlowIssue>, CoffFlowError> {
    let CoffSectionBacking::Backed { bytes, .. } = graph.section.backing else {
        return Err(CoffFlowError::UnbackedSection {
            section: graph.section.index,
        });
    };
    let start = u64::from(offset.get());
    let Some(backing) = usize::try_from(start)
        .ok()
        .and_then(|start| bytes.get(start..))
        .filter(|bytes| !bytes.is_empty())
    else {
        return Ok(Err(CoffFlowIssue::UnbackedTarget { target: start }));
    };
    // Numerical instruction pointer in the original section coordinate system.
    let typed = match graph
        .decoder
        .decode_typed(backing, VirtualAddress::new(start))
    {
        Ok(typed) => typed,
        Err(source) => return Ok(Err(CoffFlowIssue::Decode(source))),
    };
    let Some(encoded) = backing.get(..usize::from(typed.length().get())) else {
        return Ok(Err(CoffFlowIssue::TruncatedExtent {
            length: typed.length(),
        }));
    };
    let end = start + u64::from(typed.length().get());
    if let Some((owner, _)) = graph.instructions.range(offset..).next()
        && u64::from(owner.get()) < end
    {
        return Ok(Err(CoffFlowIssue::InstructionOverlap { owner: *owner }));
    }
    let (relocations, issues) = collect_instruction_relocations(index, start, end, typed, budget)?;
    Ok(Ok(CoffFlowInstruction::builder()
        .offset(offset)
        .bytes(encoded)
        .typed(typed)
        .relocations(relocations)
        .issues(issues)
        .build()))
}

fn expand<'data>(
    graph: &mut CoffRootedFlow<'_, 'data, '_>,
    instruction: &mut CoffFlowInstruction<'_>,
    dispatch: &mut DispatchState<'data>,
    queue: &mut BTreeSet<CoffSectionOffset>,
    budget: &mut PassBudget<'_>,
) -> Result<(), CoffFlowError> {
    if !instruction.issues.is_empty() {
        return Ok(());
    }
    record_byte_map(graph, instruction, budget)?;
    let Some(flow) = instruction.typed.control_flow() else {
        add_issue(
            &mut instruction.issues,
            CoffFlowIssue::UnknownControlFlow,
            budget,
        )?;
        return Ok(());
    };
    let relocated = !instruction.relocations.is_empty();
    if let Some(target) = flow.direct_target() {
        let kind = if matches!(flow, ControlFlow::DirectCall(_)) {
            CoffFlowEdgeKind::Call
        } else {
            CoffFlowEdgeKind::Branch
        };
        if relocated {
            match relocated_destination(graph, instruction, budget)? {
                Some(RelocatedDestination::Followed(offset)) => {
                    retain_edge(
                        graph,
                        instruction,
                        u64::from(offset.get()),
                        kind,
                        queue,
                        budget,
                    )?;
                }
                Some(RelocatedDestination::Exit {
                    ordinal,
                    destination,
                }) => {
                    budget.charge::<CoffFlowExit>(0)?;
                    graph.exits.push(
                        CoffFlowExit::builder()
                            .from(instruction.offset)
                            .ordinal(ordinal)
                            .kind(kind)
                            .destination(destination)
                            .build(),
                    );
                    add_issue(
                        &mut instruction.issues,
                        CoffFlowIssue::RelocatedTransfer { flow },
                        budget,
                    )?;
                }
                None => add_issue(
                    &mut instruction.issues,
                    CoffFlowIssue::RelocatedTransfer { flow },
                    budget,
                )?,
            }
        } else {
            retain_edge(graph, instruction, target.get(), kind, queue, budget)?;
        }
    } else if matches!(
        flow,
        ControlFlow::IndirectCall(_)
            | ControlFlow::IndirectJump(_)
            | ControlFlow::FarTransfer
            | ControlFlow::Interrupt
            | ControlFlow::Exception
    ) {
        expand_indirect(graph, instruction, dispatch, queue, budget, flow)?;
    }
    if flow.has_fallthrough() {
        let target =
            u64::from(instruction.offset.get()) + u64::from(instruction.typed.length().get());
        if Some(target) == section_end(graph) {
            budget.charge::<CoffFlowExit>(0)?;
            graph.exits.push(
                CoffFlowExit::builder()
                    .from(instruction.offset)
                    .kind(CoffFlowEdgeKind::Fallthrough)
                    .destination(CoffFlowExitDestination::SectionEnd)
                    .build(),
            );
        } else {
            retain_edge(
                graph,
                instruction,
                target,
                CoffFlowEdgeKind::Fallthrough,
                queue,
                budget,
            )?;
        }
    }
    Ok(())
}

/// The byte length of the walked section, when it is backed.
fn section_end(graph: &CoffRootedFlow<'_, '_, '_>) -> Option<u64> {
    match graph.section.backing {
        CoffSectionBacking::Backed { bytes, .. } => u64::try_from(bytes.len()).ok(),
        CoffSectionBacking::Unbacked { .. } => None,
    }
}

/// Follows a dispatch jump through its table, or records the indirect transfer as unresolved.
fn expand_indirect<'data>(
    graph: &mut CoffRootedFlow<'_, 'data, '_>,
    instruction: &mut CoffFlowInstruction<'_>,
    dispatch: &mut DispatchState<'data>,
    queue: &mut BTreeSet<CoffSectionOffset>,
    budget: &mut PassBudget<'_>,
    flow: ControlFlow,
) -> Result<(), CoffFlowError> {
    let relocated = !instruction.relocations.is_empty();
    let outcome = if matches!(flow, ControlFlow::IndirectJump(_)) {
        expand_dispatch(graph, instruction, dispatch, queue, budget)?
    } else {
        DispatchOutcome::NotDispatch
    };
    match outcome {
        DispatchOutcome::Followed => Ok(()),
        DispatchOutcome::Refused(cause) => add_issue(
            &mut instruction.issues,
            CoffFlowIssue::UnresolvedTable { cause },
            budget,
        ),
        DispatchOutcome::NotDispatch => {
            let issue = if relocated {
                CoffFlowIssue::RelocatedTransfer { flow }
            } else {
                CoffFlowIssue::UnresolvedTransfer { flow }
            };
            add_issue(&mut instruction.issues, issue, budget)
        }
    }
}

pub(super) fn retain_edge(
    graph: &mut CoffRootedFlow<'_, '_, '_>,
    instruction: &mut CoffFlowInstruction<'_>,
    target: u64,
    kind: CoffFlowEdgeKind,
    queue: &mut BTreeSet<CoffSectionOffset>,
    budget: &mut PassBudget<'_>,
) -> Result<(), CoffFlowError> {
    budget.charge::<CoffFlowEdge>(0)?;
    graph.edges.push(
        CoffFlowEdge::builder()
            .from(instruction.offset)
            .target(target)
            .kind(kind)
            .build(),
    );
    if kind == CoffFlowEdgeKind::Call {
        return Ok(());
    }
    if let Ok(stop) = u32::try_from(target).map(CoffSectionOffset::new)
        && graph.stops.contains(&stop)
    {
        budget.charge::<CoffCrossRootEntry>(0)?;
        graph.cross_root_entries.push(
            CoffCrossRootEntry::builder()
                .from(instruction.offset)
                .target(stop)
                .kind(kind)
                .build(),
        );
        return Ok(());
    }
    match u32::try_from(target) {
        Ok(target) => enqueue_once()
            .queue(queue)
            .attempted(&graph.attempted)
            .address(CoffSectionOffset::new(target))
            .budget(budget)
            .call()?,
        Err(_) => add_issue(
            &mut instruction.issues,
            CoffFlowIssue::UnbackedTarget { target },
            budget,
        )?,
    }
    Ok(())
}

fn refuse(
    graph: &mut CoffRootedFlow<'_, '_, '_>,
    offset: CoffSectionOffset,
    issue: CoffFlowIssue,
    budget: &mut PassBudget<'_>,
) -> Result<(), CoffFlowError> {
    budget.charge::<(CoffSectionOffset, CoffFlowIssue)>(0)?;
    graph.refused.insert(offset, issue);
    Ok(())
}
