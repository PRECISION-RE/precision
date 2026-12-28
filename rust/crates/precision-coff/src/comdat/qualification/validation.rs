use std::collections::{BTreeMap, BTreeSet};

use crate::CoffSectionIndex;
use object::{SymbolIndex, pe};
use petgraph::graphmap::DiGraphMap;
use precision_pass_host::PassBudget;

use super::diagnostics::mark_issue;
use crate::{CoffComdatError, CoffComdatGraph, CoffComdatIssue, CoffSectionDefinition};

pub(super) fn validate_links(
    graph: &mut CoffComdatGraph<'_, '_>,
    first_symbols: &BTreeMap<CoffSectionIndex, SymbolIndex>,
    invalid: &mut BTreeSet<CoffSectionIndex>,
    budget: &mut PassBudget<'_>,
) -> Result<DiGraphMap<CoffSectionIndex, ()>, CoffComdatError> {
    budget.charge_storage::<DiGraphMap<CoffSectionIndex, ()>>(0)?;
    let mut links = DiGraphMap::new();
    let mut indices = Vec::new();
    for &section in graph.sections.keys() {
        budget.charge_storage::<CoffSectionIndex>(0)?;
        indices.push(section);
        budget.charge_storage::<CoffSectionIndex>(0)?;
        links.add_node(section);
    }
    for section in indices {
        budget.checkpoint()?;
        let Some(node) = graph.sections.get(&section) else {
            continue;
        };
        let count = node.definitions.len();
        let is_comdat = node.is_comdat();
        let definition = node.sole_definition().copied();
        let name = node.section.name;
        if count > 1 {
            mark_issue(
                graph,
                invalid,
                section,
                CoffComdatIssue::DuplicateDefinition { section, count },
                budget,
            )?;
            continue;
        }
        let Some(definition) = definition else {
            if is_comdat {
                mark_issue(
                    graph,
                    invalid,
                    section,
                    CoffComdatIssue::MissingDefinition { section },
                    budget,
                )?;
            }
            continue;
        };
        let selection = definition.auxiliary().selection;
        if is_comdat {
            validate_comdat_definition(
                graph,
                first_symbols,
                invalid,
                section,
                name,
                definition,
                budget,
            )?;
        } else if selection != pe::ComdatSelection(0) {
            mark_issue(
                graph,
                invalid,
                section,
                CoffComdatIssue::UnexpectedSelection { section, selection },
                budget,
            )?;
        }
        if let Some(parent) = definition.association() {
            if let Some(destination) = graph.sections.get(&parent) {
                let parent_comdat = destination.is_comdat();
                budget.charge_storage::<(CoffSectionIndex, CoffSectionIndex)>(0)?;
                links.add_edge(section, parent, ());
                if !parent_comdat {
                    mark_issue(
                        graph,
                        invalid,
                        section,
                        CoffComdatIssue::ParentNotComdat { section, parent },
                        budget,
                    )?;
                }
            } else {
                mark_issue(
                    graph,
                    invalid,
                    section,
                    CoffComdatIssue::ParentAbsent { section, parent },
                    budget,
                )?;
            }
        }
    }
    Ok(links)
}

/// Checks the declaration of a COMDAT section against its section name and table order.
fn validate_comdat_definition(
    graph: &mut CoffComdatGraph<'_, '_>,
    first_symbols: &BTreeMap<CoffSectionIndex, SymbolIndex>,
    invalid: &mut BTreeSet<CoffSectionIndex>,
    section: CoffSectionIndex,
    name: &[u8],
    definition: CoffSectionDefinition<'_>,
    budget: &mut PassBudget<'_>,
) -> Result<(), CoffComdatError> {
    let selection = definition.auxiliary().selection;
    let original = definition.original();
    if original.name != name {
        mark_issue(
            graph,
            invalid,
            section,
            CoffComdatIssue::DefinitionName {
                section,
                symbol: original.index,
            },
            budget,
        )?;
    }
    if original.value != 0 {
        mark_issue(
            graph,
            invalid,
            section,
            CoffComdatIssue::DefinitionValue {
                section,
                symbol: original.index,
                value: original.value,
            },
            budget,
        )?;
    }
    if let Some(&first) = first_symbols.get(&section)
        && first != original.index
    {
        mark_issue(
            graph,
            invalid,
            section,
            CoffComdatIssue::DefinitionOrder {
                section,
                definition: original.index,
                first,
            },
            budget,
        )?;
    }
    if !matches!(
        selection,
        pe::IMAGE_COMDAT_SELECT_NODUPLICATES
            | pe::IMAGE_COMDAT_SELECT_ANY
            | pe::IMAGE_COMDAT_SELECT_SAME_SIZE
            | pe::IMAGE_COMDAT_SELECT_EXACT_MATCH
            | pe::IMAGE_COMDAT_SELECT_ASSOCIATIVE
            | pe::IMAGE_COMDAT_SELECT_LARGEST
            | pe::IMAGE_COMDAT_SELECT_NEWEST
    ) {
        mark_issue(
            graph,
            invalid,
            section,
            CoffComdatIssue::UnknownSelection { section, selection },
            budget,
        )?;
    }
    Ok(())
}
