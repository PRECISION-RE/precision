use precision_coff::CoffSectionOffset;
use precision_decoder::{
    GuardEdge, SwitchIndexRange, SwitchInstruction, UnsignedCondition, X86Register32,
};

use super::constants::FLAG_PATH_STEPS;
use crate::{CoffFlowEdge, CoffFlowEdgeKind, CoffFlowInstruction, CoffRootedFlow};

/// Number of index values the predecessor path of a dispatch admits, when that path has a typed form.
///
/// The typed forms are a mask whose value plus one is a power of two.
/// The second typed form: an immediate compare, then an unsigned guard on the edge that reaches the dispatch.
/// Each step follows the single incoming edge of the instruction that precedes it.
/// The path is the walked graph, not a byte sequence.
pub(super) fn admitted_index_count(
    graph: &CoffRootedFlow<'_, '_, '_>,
    dispatch: CoffSectionOffset,
) -> Option<AdmittedRange> {
    let index = index_register(graph.instructions.get(&dispatch)?)?;
    let (predecessor, edge) = single_predecessor(&graph.edges, dispatch)?;
    match graph
        .instructions
        .get(&predecessor)?
        .typed
        .switch_instruction()?
    {
        SwitchInstruction::Mask { register, mask }
            if register == index && edge == CoffFlowEdgeKind::Fallthrough =>
        {
            let count = u64::from(mask).checked_add(1)?;
            Some(AdmittedRange {
                count,
                descending: false,
            })
        }
        SwitchInstruction::Guard { condition, .. } => {
            let count = guard_count(graph, index, predecessor, condition, edge)?;
            Some(AdmittedRange {
                count,
                descending: false,
            })
        }
        SwitchInstruction::Negate { register }
            if register == index && edge == CoffFlowEdgeKind::Fallthrough =>
        {
            let (guard, guard_kind) = single_predecessor(&graph.edges, predecessor)?;
            let SwitchInstruction::Guard { condition, .. } =
                graph.instructions.get(&guard)?.typed.switch_instruction()?
            else {
                return None;
            };
            let count = guard_count(graph, index, guard, condition, guard_kind)?;
            Some(AdmittedRange {
                count,
                descending: true,
            })
        }
        _ => None,
    }
}

/// The index values that the predecessor path of a dispatch admits, and whether the index is negated first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct AdmittedRange {
    /// Number of admitted values of the compared register, from zero up.
    pub(super) count: u64,
    /// Whether the dispatch index is the negation of the compared register, so the values run downwards.
    pub(super) descending: bool,
}

/// The count that the compare before a guard admits, on the edge that reaches the next instruction of the path.
fn guard_count(
    graph: &CoffRootedFlow<'_, '_, '_>,
    index: X86Register32,
    guard: CoffSectionOffset,
    condition: UnsignedCondition,
    edge: CoffFlowEdgeKind,
) -> Option<u64> {
    let guard_edge = match edge {
        CoffFlowEdgeKind::Fallthrough => GuardEdge::Fallthrough,
        CoffFlowEdgeKind::Branch => GuardEdge::Taken,
        CoffFlowEdgeKind::Call | CoffFlowEdgeKind::TableEntry => return None,
    };
    compare_range(graph, index, guard, condition, guard_edge)
}

/// The index register of a dispatch jump or of a byte-index load, which both address a table by it.
pub(super) fn index_register(instruction: &CoffFlowInstruction<'_>) -> Option<X86Register32> {
    match instruction.typed.switch_instruction()? {
        SwitchInstruction::Dispatch { index, .. }
        | SwitchInstruction::ByteIndexLoad { index, .. } => Some(index),
        _ => None,
    }
}

/// The range of a guard whose immediately preceding instruction compares the same index register.
fn compare_range(
    graph: &CoffRootedFlow<'_, '_, '_>,
    index: X86Register32,
    guard: CoffSectionOffset,
    condition: UnsignedCondition,
    guard_edge: GuardEdge,
) -> Option<u64> {
    let read = condition.flags_read();
    let mut successor = guard;
    for _ in 0..FLAG_PATH_STEPS {
        let (predecessor, edge) = single_predecessor(&graph.edges, successor)?;
        if edge != CoffFlowEdgeKind::Fallthrough {
            return None;
        }
        let instruction = graph.instructions.get(&predecessor)?;
        if let Some(SwitchInstruction::Compare { register, bound }) =
            instruction.typed.switch_instruction()
        {
            if register != index {
                return None;
            }
            return SwitchIndexRange::from_guard(bound, condition, guard_edge)
                .map(SwitchIndexRange::count);
        }
        if instruction.typed.flags_written()?.intersects(read) {
            return None;
        }
        successor = predecessor;
    }
    None
}

/// The unique non-call incoming edge of `target`, with the kind of that edge.
pub(super) fn single_predecessor(
    edges: &[CoffFlowEdge],
    target: CoffSectionOffset,
) -> Option<(CoffSectionOffset, CoffFlowEdgeKind)> {
    let mut incoming = edges.iter().filter(|edge| {
        edge.kind != CoffFlowEdgeKind::Call && edge.target == u64::from(target.get())
    });
    let edge = incoming.next()?;
    if incoming.next().is_some() {
        return None;
    }
    Some((edge.from, edge.kind))
}
