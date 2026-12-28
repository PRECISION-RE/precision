use super::{DerivedCatalog, DerivedError, NamespaceState, PendingCause};
use crate::JournalError;
use petgraph::algo::kosaraju_scc;
use precision_claims::NamespaceId;
use precision_clock::Clock;
use precision_project_format::ProjectManifest;
use precision_store::StoreRead;
use std::collections::BTreeSet;
use std::ops::ControlFlow;
use std::sync::Arc;

/// Prospective retained-plus-candidate graph; no native recipe declares a finite cyclic solver.
#[tracing::instrument(level = "info", skip_all, err)]
pub(crate) fn exclude_unjustified_cycles(
    manifest: &ProjectManifest,
    catalog: &mut DerivedCatalog,
    reader: Option<&dyn StoreRead>,
    bounds: &precision_resource_bounds::ResourceBounds,
    clock: Arc<dyn Clock>,
) -> Result<ControlFlow<()>, JournalError> {
    let mut declarations = precision_pass_host::PassBudget::resource_declarations();
    declarations.declare(
        precision_resource_bounds::ResourceBound::PassTimeBudget,
        precision_resource_bounds::BoundRole::Attestation,
    );
    let owner = precision_resource_bounds::ResourceRunOwner::builder()
        .bounds(bounds)
        .declarations(&declarations)
        .build();
    let context = precision_pass_host::PassContext::builder()
        .resources(owner.resources())
        .deadline(precision_pass_host::Deadline::starting_with(
            clock,
            bounds.pass_time_budget(),
        ))
        .build();
    let mut budget = precision_pass_host::PassBudget::new(&context);
    let ControlFlow::Continue(prospective) =
        super::dependency_graph::prospective_graph(manifest, catalog, reader, bounds, &mut budget)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    prospective.note_unknown();
    let graph = prospective.graph;
    for _ in graph.nodes() {
        budget
            .charge::<NamespaceId>(0)
            .map_err(DerivedError::from)?;
    }
    tracing::debug!(
        phase = "strongly connected components",
        "cycle exclusion phase entered"
    );
    let components = kosaraju_scc(&graph);
    tracing::debug!(
        phase = "strongly connected components",
        count = components.len(),
        "cycle exclusion phase completed"
    );
    for mut component in components {
        let Some(first) = component.first() else {
            continue;
        };
        if component.len() == 1 && !graph.contains_edge(*first, *first) {
            continue;
        }
        component.sort_unstable();
        for namespace in &component {
            if let Some(held) = catalog.namespaces.get_mut(namespace) {
                for _ in &component {
                    budget
                        .charge::<NamespaceId>(0)
                        .map_err(DerivedError::from)?;
                }
                held.set_state(NamespaceState::Pending {
                    cause: PendingCause::Cycle {
                        namespaces: component.clone(),
                    },
                });
            }
        }
    }
    budget
        .checkpoint()
        .inspect_err(|error| {
            tracing::info!(?error, "cycle exclusion budget checkpoint refused");
        })
        .map_err(DerivedError::from)?;
    owner
        .validate_publication()
        .map_err(precision_pass_host::PassStop::from)
        .map_err(DerivedError::from)?;
    Ok(ControlFlow::Continue(()))
}

/// Stable provider-before-consumer component order over the same prospective graph.
#[tracing::instrument(level = "info", skip_all, err)]
pub(crate) fn dependency_order(
    manifest: &ProjectManifest,
    catalog: &DerivedCatalog,
    reader: Option<&dyn StoreRead>,
    bounds: &precision_resource_bounds::ResourceBounds,
    budget: &mut precision_pass_host::PassBudget<'_>,
) -> Result<ControlFlow<(), Vec<NamespaceId>>, JournalError> {
    let ControlFlow::Continue(prospective) =
        super::dependency_graph::prospective_graph(manifest, catalog, reader, bounds, budget)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    prospective.note_unknown();
    let graph = prospective.graph;
    for _ in graph.nodes() {
        budget
            .charge::<NamespaceId>(0)
            .map_err(DerivedError::from)?;
    }
    tracing::debug!(
        phase = "strongly connected components",
        "dependency ordering phase entered"
    );
    let mut components = kosaraju_scc(&graph);
    tracing::debug!(
        phase = "strongly connected components",
        count = components.len(),
        "dependency ordering phase completed"
    );
    for component in &mut components {
        component.sort_unstable();
    }
    components.sort_unstable();
    let mut emitted = BTreeSet::new();
    let mut ordered = Vec::new();
    while !components.is_empty() {
        budget.checkpoint().map_err(DerivedError::from)?;
        let ready = components.iter().position(|component| {
            component.iter().all(|namespace| {
                graph.neighbors(*namespace).all(|provider| {
                    component.binary_search(&provider).is_ok() || emitted.contains(&provider)
                })
            })
        });
        let Some(index) = ready else {
            return Err(DerivedError::ComponentOrder {
                namespaces: components.into_iter().flatten().collect(),
            }
            .into());
        };
        for namespace in components.remove(index) {
            budget
                .charge::<NamespaceId>(0)
                .map_err(DerivedError::from)?;
            emitted.insert(namespace);
            budget
                .charge::<NamespaceId>(0)
                .map_err(DerivedError::from)?;
            ordered.push(namespace);
        }
    }
    Ok(ControlFlow::Continue(ordered))
}
