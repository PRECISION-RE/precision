use super::read_dependency::{DependencyRelation, assess};
use super::retention_measure::exceeded_limit;
use super::storage::{tables_of, visit_observations};
use super::{DerivedCatalog, DerivedError};
use crate::JournalError;
use petgraph::graphmap::DiGraphMap;
use precision_claims::{NamespaceId, ReadObservation, SelectedAnalysis};
use precision_pass_host::PassBudget;
use precision_project_format::ProjectManifest;
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_store::StoreRead;
use std::collections::BTreeSet;
use std::ops::ControlFlow;

/// The selected scope graph and the namespaces whose edges it could not complete.
pub(crate) struct ProspectiveGraph {
    /// Every selected namespace as a node, with every edge that could be read.
    pub(crate) graph: DiGraphMap<NamespaceId, ()>,
    /// Consumers with unread certificate rows or unresolved provider output scope.
    /// Missing edges prove neither independence nor a cycle.
    pub(crate) unknown: BTreeSet<NamespaceId>,
}

impl ProspectiveGraph {
    /// States that the unknown nodes are judged from their known edges only.
    pub(crate) fn note_unknown(&self) {
        if !self.unknown.is_empty() {
            tracing::warn!(
                namespaces = ?self.unknown,
                "selected dependency edges are incomplete; only known positive edges establish cycles"
            );
        }
    }
}

/// Selected scope graph with known edges and explicit incomplete consumers.
///
/// The reads of a consumer the catalogue holds are read from it; the reads it left in the store are paged from
/// `reader` one row at a time and never charged as entries, so a namespace held out of the view still contributes
/// every edge it contributes under default bounds.
/// An unresolved provider scope leaves the consumer's edges incomplete without adding a speculative edge.
///
/// A held namespace whose read source exceeds pass memory keeps its known edges and has unknown remaining edges.
/// Unknown edges do not establish independence or a cycle.
///
/// # Errors
///
/// [`DerivedError::ItemsNotLoaded`] when a selected namespace left its reads in the store and no reader is given, the
/// refusals of the paged rows, and the budget refusals.
#[tracing::instrument(level = "info", skip_all, err)]
pub(crate) fn prospective_graph(
    manifest: &ProjectManifest,
    catalog: &DerivedCatalog,
    reader: Option<&dyn StoreRead>,
    bounds: &ResourceBounds,
    budget: &mut PassBudget<'_>,
) -> Result<ControlFlow<(), ProspectiveGraph>, JournalError> {
    let selected = manifest.selected_analysis();
    let mut growth = GraphGrowth::over(catalog, selected, budget)?;
    for selection in selected {
        let consumer = selection.namespace;
        let Some(held) = catalog.namespaces.get(&consumer) else {
            // A selected namespace the pass memory could not verify is held out of the catalogue: its edges are unknown.
            if catalog.metadata_unverified(consumer) {
                growth.note_unknown(consumer)?;
            }
            continue;
        };
        if let Some(reads) = held.reads.loaded() {
            for observation in reads.observations() {
                growth.counts.loaded = growth.counts.loaded.saturating_add(1);
                growth.add_edges(consumer, observation)?;
            }
            continue;
        }
        let Some(reader) = reader else {
            return Err(catalog
                .reads(consumer)
                .err()
                .unwrap_or(DerivedError::NonCanonical)
                .into());
        };
        let tables = tables_of(reader, consumer)?;
        let reads = held.header().counts.reads;
        let paged = visit_observations(reader, &tables, consumer, reads, bounds, |observation| {
            growth.counts.paged = growth.counts.paged.saturating_add(1);
            growth
                .add_edges(consumer, &observation)
                .map_err(JournalError::from)
        });
        match paged {
            Err(error) if exceeded_limit(held.header(), bounds).is_some() => {
                let Some(attempted) = refused_pass_memory(&error, consumer, bounds) else {
                    return Err(error);
                };
                tracing::warn!(
                    namespace = ?consumer,
                    attempted_bytes = attempted,
                    "a held namespace cannot verify its read source within pass memory: its edges are unknown"
                );
                growth.note_unknown(consumer)?;
            }
            other => {
                if other?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
            }
        }
    }
    Ok(ControlFlow::Continue(growth.finish()))
}

/// Bytes a read source of `consumer` attempted beyond the pass memory, `None` for any other refusal.
fn refused_pass_memory(
    error: &JournalError,
    consumer: NamespaceId,
    bounds: &ResourceBounds,
) -> Option<u64> {
    match error {
        JournalError::Derived(DerivedError::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            attempted,
            ..
        })) => Some(*attempted),
        JournalError::Derived(DerivedError::NamespaceUnverified { outcome })
            if outcome.namespace == consumer
                && outcome.limit == bounds.limit(ResourceBound::PassMemory)
                && outcome.figure.bytes() > outcome.limit =>
        {
            Some(outcome.figure.bytes())
        }
        _ => None,
    }
}

/// Work of one graph traversal, reported when it ends.
#[derive(Default)]
struct GraphCounts {
    selected: usize,
    loaded: usize,
    paged: usize,
    assessments: usize,
    nodes: usize,
    edges: usize,
}

impl Drop for GraphCounts {
    fn drop(&mut self) {
        tracing::info!(
            selected = self.selected,
            loaded = self.loaded,
            paged = self.paged,
            assessments = self.assessments,
            nodes = self.nodes,
            edges = self.edges,
            "prospective graph traversal counts"
        );
    }
}

/// The graph under construction, charged to the budget of its run.
struct GraphGrowth<'view, 'budget, 'context> {
    catalog: &'view DerivedCatalog,
    selected: &'view [SelectedAnalysis],
    budget: &'budget mut PassBudget<'context>,
    graph: DiGraphMap<NamespaceId, ()>,
    unknown: BTreeSet<NamespaceId>,
    counts: GraphCounts,
}

impl<'view, 'budget, 'context> GraphGrowth<'view, 'budget, 'context> {
    /// Starts with every selected namespace as a node.
    fn over(
        catalog: &'view DerivedCatalog,
        selected: &'view [SelectedAnalysis],
        budget: &'budget mut PassBudget<'context>,
    ) -> Result<Self, DerivedError> {
        let mut graph = DiGraphMap::new();
        let mut counts = GraphCounts {
            selected: selected.len(),
            ..GraphCounts::default()
        };
        for selection in selected {
            budget.charge::<NamespaceId>(0)?;
            graph.add_node(selection.namespace);
            counts.nodes = graph.node_count();
        }
        Ok(Self {
            catalog,
            selected,
            budget,
            graph,
            unknown: BTreeSet::new(),
            counts,
        })
    }

    fn note_unknown(&mut self, consumer: NamespaceId) -> Result<(), DerivedError> {
        if !self.unknown.contains(&consumer) {
            self.budget.charge_storage::<NamespaceId>(0)?;
            self.unknown.insert(consumer);
        }
        Ok(())
    }

    /// Adds the edges one read observation of `consumer` makes to the selected providers it depends on.
    fn add_edges(
        &mut self,
        consumer: NamespaceId,
        observation: &ReadObservation,
    ) -> Result<(), DerivedError> {
        for selection in self.selected {
            let provider = selection.namespace;
            self.budget.checkpoint()?;
            self.counts.assessments = self.counts.assessments.saturating_add(1);
            match assess(
                observation.selector(),
                provider,
                self.catalog.recipe(provider),
            ) {
                DependencyRelation::Dependency if !self.graph.contains_edge(consumer, provider) => {
                    self.budget.charge::<(NamespaceId, NamespaceId)>(0)?;
                    self.graph.add_edge(consumer, provider, ());
                    self.counts.edges = self.graph.edge_count();
                }
                DependencyRelation::Unresolved => self.note_unknown(consumer)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn finish(self) -> ProspectiveGraph {
        ProspectiveGraph {
            graph: self.graph,
            unknown: self.unknown,
        }
    }
}
