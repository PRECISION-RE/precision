//! The dependency graph of a catalogue whose held namespaces left their reads in the store.

use std::collections::BTreeMap;
use std::sync::Arc;

use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;
use precision_project_format::ProjectManifest;
use precision_resource_bounds::ResourceBounds;
use precision_store::Store;

use super::support::{selection_of, stored_header};
use crate::Sequence;
use crate::derived::components::exclude_unjustified_cycles;
use crate::derived::dependency_graph::prospective_graph;
use crate::derived::storage::{ItemFixture, item_fixture, visit_observations};
use crate::derived::{CatalogNamespace, DerivedCatalog, NamespaceState, Part};

/// How the pass memory that cannot read the stored reads stands to the namespace that holds them.
#[derive(Clone, Copy)]
enum Retention {
    /// The recorded memory exceeds the pass memory, so the bounds hold the namespace.
    Held,
    /// The recorded memory fits the pass memory.
    Fits,
    /// The catalogue read left the namespace out: its header could not be validated.
    Unverified,
}

/// Namespace of the fixture, its graph, its state in the view and the outcome of its reads.
type UnreadableReadsOutcome = (
    NamespaceId,
    Result<crate::derived::dependency_graph::ProspectiveGraph, crate::JournalError>,
    Result<Option<NamespaceState>, crate::JournalError>,
    Result<(), crate::JournalError>,
);

/// Visits the only read of `fixture` under `pass_memory`.
fn visit_reads(fixture: &ItemFixture, pass_memory: u64) -> Result<(), crate::JournalError> {
    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(pass_memory)
        .build();
    let reader = fixture.store.read().unwrap();
    let mut observed = 0;
    let visited = visit_observations(
        &reader,
        &fixture.tables,
        fixture.source.namespace,
        1,
        &bounds,
        |_| {
            observed += 1;
            Ok(())
        },
    )?;
    assert!(visited.is_continue(), "observation visit stopped");
    assert_eq!(observed, 1);
    Ok(())
}

/// The least pass memory that visits the reads of `fixture`.
fn read_minimum(fixture: &ItemFixture) -> u64 {
    let mut high = 1;
    while visit_reads(fixture, high).is_err() {
        high *= 2;
    }
    let mut low = high / 2;
    while low + 1 < high {
        let middle = low + (high - low) / 2;
        if visit_reads(fixture, middle).is_ok() {
            high = middle;
        } else {
            low = middle;
        }
    }
    high
}

/// A catalogue that serves `namespace` with every part left in the store.
fn served_catalogue(
    namespace: NamespaceId,
    header: crate::derived::storage::NamespaceHeader,
) -> DerivedCatalog {
    let held = CatalogNamespace {
        header,
        claims: Part::Stored,
        reads: Part::Stored,
        qualification: Part::Stored,
    };
    DerivedCatalog::builder()
        .incarnation(InputIdentity::of_content(b"incarnation"))
        .revision(Sequence::new(1))
        .namespaces(BTreeMap::from([(namespace, held)]))
        .build()
}

/// A catalogue that leaves out `namespace`, whose header `pass_memory` cannot validate.
fn unverified_catalogue(namespace: NamespaceId, pass_memory: u64) -> DerivedCatalog {
    let outcome = crate::NamespaceUnverified {
        namespace,
        operation: crate::UnverifiedOperation::HeaderValidation,
        limit: pass_memory,
        figure: crate::UnverifiedFigure::LowerBound(pass_memory + 1),
    };
    DerivedCatalog::builder()
        .incarnation(InputIdentity::of_content(b"incarnation"))
        .revision(Sequence::new(1))
        .namespaces(BTreeMap::new())
        .unverified(std::collections::BTreeSet::from([outcome]))
        .build()
}

/// Read and graph behavior one byte below the least pass memory that reads the stored reads.
fn graph_with_unreadable_reads(retention: Retention) -> UnreadableReadsOutcome {
    let fixture = item_fixture();
    fixture.install_catalogue();
    let mut header = stored_header();
    let namespace = header.recipe.namespace().unwrap();
    let pass_memory = read_minimum(&fixture) - 1;
    let manifest = ProjectManifest::builder()
        .selected_analysis(selection_of([&header.recipe], "dependency-graph-test"))
        .build();
    let catalog = match retention {
        Retention::Held => {
            header.memory = pass_memory + 1;
            served_catalogue(namespace, header)
        }
        Retention::Fits => {
            header.memory = pass_memory;
            served_catalogue(namespace, header)
        }
        Retention::Unverified => unverified_catalogue(namespace, pass_memory),
    };
    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(pass_memory)
        .build();
    let source_refusal = visit_reads(&fixture, pass_memory);
    let reader = fixture.store.read().unwrap();
    let graph = with_budget(&bounds, |budget| {
        prospective_graph(&manifest, &catalog, Some(&reader), &bounds, budget)
    })
    .map(|flow| match flow {
        std::ops::ControlFlow::Continue(graph) => graph,
        std::ops::ControlFlow::Break(()) => panic!("graph construction stopped"),
    });
    let mut after = catalog.clone();
    let state = exclude_unjustified_cycles(
        &manifest,
        &mut after,
        Some(&reader),
        &bounds,
        Arc::new(precision_clock::SystemClock),
    )
    .map(|flow| match flow {
        std::ops::ControlFlow::Continue(()) => after.state(namespace).cloned(),
        std::ops::ControlFlow::Break(()) => panic!("cycle exclusion stopped"),
    });
    (namespace, graph, state, source_refusal)
}

fn with_budget<T>(
    bounds: &ResourceBounds,
    run: impl FnOnce(&mut precision_pass_host::PassBudget<'_>) -> T,
) -> T {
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
            Arc::new(precision_clock::SystemClock),
            bounds.pass_time_budget(),
        ))
        .build();
    let mut budget = precision_pass_host::PassBudget::new(&context);
    run(&mut budget)
}

#[test]
fn graph_node_storage_is_admitted_before_allocation() {
    use precision_resource_bounds::{ResourceBound, ResourceBoundError};

    let header = stored_header();
    let manifest = ProjectManifest::builder()
        .selected_analysis(selection_of([&header.recipe], "graph-admission-test"))
        .build();
    let catalog = DerivedCatalog::builder()
        .incarnation(precision_binary_model::InputIdentity::of_content(
            b"graph-admission",
        ))
        .revision(Sequence::new(1))
        .namespaces(BTreeMap::new())
        .build();
    let bounds = ResourceBounds::builder().pass_memory_bytes(0).build();
    with_budget(&bounds, |budget| {
        let mut result = None;
        let allocations = allocation_counter::measure(|| {
            result = Some(prospective_graph(
                &manifest, &catalog, None, &bounds, budget,
            ));
        });
        assert!(matches!(result, Some(Err(crate::JournalError::Derived(
            crate::DerivedError::Graph(precision_pass_host::PassStop::Bound(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory, limit: 0, attempted
                }
            ))
        ))) if attempted == size_of::<NamespaceId>() as u64));
        assert_eq!(allocations.bytes_max, 0, "{allocations:?}");
    });
}

#[test]
fn a_held_selected_namespace_with_unverified_reads_stays_a_node_and_refuses_nothing() {
    let (namespace, graph, _, _) = graph_with_unreadable_reads(Retention::Held);

    let prospective = graph.expect("the held namespace refuses no write");

    assert!(
        prospective.graph.contains_node(namespace),
        "the namespace stays a node"
    );
    assert_eq!(
        prospective.graph.edge_count(),
        0,
        "no edge was found in the unverified source"
    );
    assert_eq!(
        prospective.unknown,
        std::collections::BTreeSet::from([namespace]),
        "the source edges are marked unknown, not absent"
    );
}

#[test]
fn a_namespace_with_unknown_edges_is_never_put_on_a_cycle_by_the_absence_of_them() {
    let (_, _, state, _) = graph_with_unreadable_reads(Retention::Held);

    assert_eq!(
        state.expect("the cycle exclusion refuses nothing for an unknown node"),
        Some(NamespaceState::Current),
        "the unknown node keeps the state it had"
    );
}

#[test]
fn a_namespace_the_bounds_do_not_hold_keeps_the_source_memory_refusal() {
    let (_, graph, _, source) = graph_with_unreadable_reads(Retention::Fits);

    let refused = graph.err().expect("a refusal");

    let source_refusal = source.expect_err("source admission refuses the read");
    let (
        crate::JournalError::Derived(crate::DerivedError::NamespaceUnverified { outcome: refused }),
        crate::JournalError::Derived(crate::DerivedError::NamespaceUnverified { outcome: source }),
    ) = (&refused, &source_refusal)
    else {
        panic!("graph {refused:?}, source {source_refusal:?}");
    };
    assert_eq!(
        refused, source,
        "the graph reports the outcome of the reads"
    );
}

#[test]
fn a_selected_namespace_the_pass_memory_could_not_verify_is_an_unknown_node() {
    let (namespace, graph, state, _) = graph_with_unreadable_reads(Retention::Unverified);

    let prospective = graph.expect("an unverified namespace refuses no write");

    assert!(prospective.graph.contains_node(namespace));
    assert_eq!(
        prospective.unknown,
        std::collections::BTreeSet::from([namespace]),
        "a namespace held out of the catalogue is an unknown node, never one without reads"
    );
    assert_eq!(state.expect("the cycle exclusion refuses nothing"), None);
}

#[test]
fn a_loaded_consumer_keeps_uncertainty_about_an_unverified_providers_output_scope() {
    use precision_binary_model::InputIdentity;
    use precision_claims::{FactKind, ReadCertificate, ReadObservation, ReadSelector};
    use std::collections::BTreeSet;

    let header = stored_header();
    let consumer = header.recipe.namespace().unwrap();
    let mut provider_recipe = header.recipe.clone();
    provider_recipe.qualification = InputIdentity::of_content(b"another-qualified-provider");
    let provider = provider_recipe.namespace().unwrap();
    let manifest = ProjectManifest::builder()
        .selected_analysis(selection_of(
            [&header.recipe, &provider_recipe],
            "dependency-scope-test",
        ))
        .build();
    let reads = ReadCertificate::new(vec![
        ReadObservation::builder()
            .selector(ReadSelector::Enumeration {
                input: None,
                stage: None,
                kind: FactKind::NoReturn,
            })
            .witness(InputIdentity::of_content(
                b"complete-native-input-observation",
            ))
            .build(),
    ]);
    let bounds = ResourceBounds::default();
    let limit = bounds.limit(precision_resource_bounds::ResourceBound::PassMemory);
    let catalog = DerivedCatalog::builder()
        .incarnation(InputIdentity::of_content(b"incarnation"))
        .revision(Sequence::new(1))
        .namespaces(BTreeMap::from([(
            consumer,
            CatalogNamespace {
                header,
                claims: Part::Stored,
                reads: Part::Loaded(reads),
                qualification: Part::Stored,
            },
        )]))
        .unverified(BTreeSet::from([crate::NamespaceUnverified {
            namespace: provider,
            operation: crate::UnverifiedOperation::HeaderValidation,
            limit,
            figure: crate::UnverifiedFigure::LowerBound(limit + 1),
        }]))
        .build();
    let graph = with_budget(&bounds, |budget| {
        prospective_graph(&manifest, &catalog, None, &bounds, budget)
    })
    .unwrap();
    let std::ops::ControlFlow::Continue(graph) = graph else {
        panic!("graph construction stopped");
    };
    assert_eq!(graph.graph.node_count(), 2);
    assert_eq!(graph.graph.edge_count(), 0);
    assert_eq!(graph.unknown, BTreeSet::from([consumer, provider]));
}
