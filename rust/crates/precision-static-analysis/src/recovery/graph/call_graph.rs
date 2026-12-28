use crate::admission::charge_transfer_resolution;
use crate::{CallGraph, CallGraphEdge, EdgeKind, FunctionCandidate};
use precision_binary_model::VirtualAddress;
use precision_pass_host::{PassBudget, PassStop};
use std::collections::BTreeSet;

/// Caller ownership follows candidate blocks, including their scoped terminal calls.
pub(in crate::recovery) fn build(
    functions: &[FunctionCandidate],
    budget: &mut PassBudget<'_>,
) -> Result<CallGraph, PassStop> {
    budget.charge::<CallGraph>(0)?;
    let mut entries = BTreeSet::new();
    for function in functions {
        budget.checkpoint()?;
        if !entries.contains(&function.entry) {
            budget.charge_storage::<VirtualAddress>(0)?;
            entries.insert(function.entry);
        }
    }
    let mut nodes = Vec::new();
    for entry in &entries {
        budget.charge::<VirtualAddress>(0)?;
        nodes.push(*entry);
    }
    let mut edges = Vec::new();
    for function in functions {
        for block in &function.blocks {
            for transfer in &block.successors {
                budget.checkpoint()?;
                if !matches!(
                    transfer.kind,
                    EdgeKind::Call | EdgeKind::IndirectCall | EdgeKind::TailCall
                ) {
                    continue;
                }
                budget.charge::<CallGraphEdge>(0)?;
                charge_transfer_resolution(transfer.resolution.as_ref(), budget)?;
                edges.push(
                    CallGraphEdge::builder()
                        .caller(function.entry)
                        .maybe_callee(transfer.target.filter(|target| entries.contains(target)))
                        .transfer(transfer.clone())
                        .build(),
                );
            }
        }
    }
    edges.sort_unstable_by_key(|edge| (edge.caller, edge.transfer.source));
    budget.checkpoint()?;
    Ok(CallGraph::builder().functions(nodes).edges(edges).build())
}

#[cfg(test)]
mod tests;
