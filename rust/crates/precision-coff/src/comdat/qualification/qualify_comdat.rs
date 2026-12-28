use std::collections::{BTreeMap, BTreeSet};

use precision_pass_host::PassBudget;

use super::{
    collection::collect_sections, propagation::propagate_roots, validation::validate_links,
};
use crate::{CoffComdatError, CoffComdatGraph, CoffMaterial};

/// Qualify complete original COMDAT association chains without a function-extent inference.
///
/// # Errors
/// Original malformed source or cumulative graph/traversal budget refusal.
#[bon::builder]
pub fn qualify_comdat<'source, 'data>(
    material: &'source CoffMaterial<'data>,
    budget: &mut PassBudget<'_>,
) -> Result<CoffComdatGraph<'source, 'data>, CoffComdatError> {
    budget.checkpoint()?;
    budget.charge_storage::<CoffComdatGraph<'source, 'data>>(0)?;
    let mut graph = CoffComdatGraph::builder()
        .material(material)
        .sections(BTreeMap::new())
        .unplaced_definitions(Vec::new())
        .issues(Vec::new())
        .build();
    let first_symbols = collect_sections(&mut graph, budget)?;
    let mut invalid = BTreeSet::new();
    let links = validate_links(&mut graph, &first_symbols, &mut invalid, budget)?;
    propagate_roots(&mut graph, &links, &mut invalid, budget)?;
    Ok(graph)
}
