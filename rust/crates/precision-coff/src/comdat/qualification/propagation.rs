use std::collections::BTreeSet;

use crate::CoffSectionIndex;
use petgraph::{Direction, algo::kosaraju_scc, graphmap::DiGraphMap};
use precision_pass_host::{PassBudget, enqueue_once};

use super::diagnostics::{invalidate, retain_issue};
use crate::{CoffComdatError, CoffComdatGraph, CoffComdatIssue};

pub(super) fn propagate_roots(
    graph: &mut CoffComdatGraph<'_, '_>,
    links: &DiGraphMap<CoffSectionIndex, ()>,
    invalid: &mut BTreeSet<CoffSectionIndex>,
    budget: &mut PassBudget<'_>,
) -> Result<(), CoffComdatError> {
    budget.checkpoint()?;
    budget.charge_storage::<Vec<Vec<CoffSectionIndex>>>(
        links
            .node_count()
            .saturating_mul(size_of::<Vec<CoffSectionIndex>>() + size_of::<CoffSectionIndex>()),
    )?;
    budget.charge_storage::<Vec<CoffSectionIndex>>(
        links
            .node_count()
            .saturating_mul(size_of::<CoffSectionIndex>()),
    )?;
    let mut components = kosaraju_scc(links);
    budget.checkpoint()?;
    for component in &mut components {
        component.sort_unstable();
    }
    components.sort_unstable();
    for component in components {
        let cyclic = component.len() > 1
            || component
                .first()
                .is_some_and(|&section| links.contains_edge(section, section));
        if cyclic {
            for &section in &component {
                invalidate(invalid, section, budget)?;
            }
            retain_issue(
                graph,
                CoffComdatIssue::Cycle {
                    sections: component,
                },
                budget,
            )?;
        }
    }
    let mut queue = BTreeSet::new();
    let mut attempted = BTreeSet::new();
    for (&section, node) in &mut graph.sections {
        budget.checkpoint()?;
        if node.is_comdat() && !invalid.contains(&section) && node.declared_parent().is_none() {
            node.root = Some(section);
            enqueue_once()
                .queue(&mut queue)
                .attempted(&attempted)
                .address(section)
                .budget(budget)
                .call()?;
        }
    }
    while let Some(section) = queue.pop_first() {
        budget.charge_storage::<CoffSectionIndex>(0)?;
        attempted.insert(section);
        let Some(root) = graph.sections.get(&section).and_then(|node| node.root) else {
            continue;
        };
        for dependent in links.neighbors_directed(section, Direction::Incoming) {
            budget.checkpoint()?;
            if invalid.contains(&dependent) {
                continue;
            }
            if let Some(node) = graph.sections.get_mut(&dependent) {
                node.root = Some(root);
            }
            enqueue_once()
                .queue(&mut queue)
                .attempted(&attempted)
                .address(dependent)
                .budget(budget)
                .call()?;
        }
    }
    Ok(())
}
