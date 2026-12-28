use std::collections::{BTreeMap, btree_map::Entry};

use crate::CoffSectionIndex;
use object::SymbolIndex;
use precision_pass_host::PassBudget;

use super::diagnostics::retain_issue;
use crate::CoffSectionDefinition;
use crate::comdat::{CoffComdatError, CoffComdatGraph, CoffComdatIssue, CoffComdatSection};

pub(super) fn collect_sections(
    graph: &mut CoffComdatGraph<'_, '_>,
    budget: &mut PassBudget<'_>,
) -> Result<BTreeMap<CoffSectionIndex, SymbolIndex>, CoffComdatError> {
    if let Some(headers) = graph.material.section_headers() {
        for ordinal in 0..headers.len() {
            let index = CoffSectionIndex::new(ordinal + 1);
            if let Some(section) = graph.material.section(index.native(), budget)? {
                budget.charge_storage::<CoffComdatSection<'_>>(0)?;
                graph.sections.insert(
                    index,
                    CoffComdatSection::builder()
                        .section(section)
                        .definitions(Vec::new())
                        .build(),
                );
            }
        }
    }
    let mut first_symbols = BTreeMap::new();
    if let Some(mut cursor) = graph.material.symbols() {
        while let Some(original) = cursor.next_record(budget)? {
            if original.section_number.0 > 0 {
                let section =
                    CoffSectionIndex::new(usize::try_from(original.section_number.0).map_err(
                        |_| CoffComdatError::OwnerDomain {
                            symbol: original.index,
                            number: original.section_number.0,
                        },
                    )?);
                if let Entry::Vacant(entry) = first_symbols.entry(section) {
                    budget.charge_storage::<(CoffSectionIndex, SymbolIndex)>(0)?;
                    entry.insert(original.index);
                }
                if let Some(definition) =
                    graph.material.section_definition(original.index, budget)?
                {
                    budget.charge_storage::<CoffSectionDefinition<'_>>(0)?;
                    if let Some(node) = graph.sections.get_mut(&section) {
                        node.definitions.push(definition);
                    } else {
                        graph.unplaced_definitions.push(definition);
                        retain_issue(
                            graph,
                            CoffComdatIssue::DefinitionSectionAbsent {
                                symbol: original.index,
                                section,
                            },
                            budget,
                        )?;
                    }
                }
            }
        }
    }
    Ok(first_symbols)
}
