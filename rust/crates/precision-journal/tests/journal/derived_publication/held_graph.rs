//! Namespaces beside a held one: the independent ones stay current and keep their analysis room, an unselected current
//! one is held like a selected one, and a dependency cycle through a held namespace is the cycle the loaded reads give.

use precision_claims::{NamespaceId, ReadSelector};
use precision_journal::{
    AppendRequest, Journal, ManifestEdit, NamespaceState, PendingCause, PublicationOutcome,
    PublicationResources, RetentionLimit,
};
use precision_resource_bounds::ResourceBounds;
use precision_store::Store;

use super::support::{chained_code, native_selectors, publish_unselected};
use crate::common::native_publication::{NativeFixture, native_fixture};
use crate::common::{Project, person};

/// Blocks of the larger namespace: its 161 entries sit far above what a run charges for its dependency graph.
const LARGE_BLOCKS: usize = 40;

/// The larger namespace.
fn large() -> NativeFixture {
    native_fixture(&chained_code(LARGE_BLOCKS))
}

/// The smaller one: a single instruction and a return.
fn small() -> NativeFixture {
    native_fixture(&[0x90, 0xc3])
}

fn entries(journal: &Journal<impl Store>, namespace: NamespaceId) -> u64 {
    let summary = journal
        .namespace_summaries_page(None, None, 16)
        .unwrap()
        .continue_value()
        .expect("summary page completed")
        .items
        .into_iter()
        .find(|summary| summary.namespace == namespace)
        .expect("the namespace has a header");
    summary.claim_rows + summary.read_rows
}

fn state(journal: &Journal<impl Store>, namespace: NamespaceId) -> NamespaceState {
    journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed")
        .namespace_state(namespace)
        .cloned()
        .expect("the namespace has a header")
}

/// An entry count that admits `admitted` and refuses `refused`.
fn between(project: &Project, admitted: NamespaceId, refused: NamespaceId) -> ResourceBounds {
    let (low, high) = (
        entries(&project.journal, admitted),
        entries(&project.journal, refused),
    );
    assert!(low < high, "the fixtures must differ in size: {low} {high}");
    ResourceBounds::builder().entry_count(high - 1).build()
}

fn append_input(project: &Project) {
    project
        .journal
        .append(
            &AppendRequest::builder()
                .attribution(person())
                .edits(Vec::new())
                .manifest_edits(vec![ManifestEdit::add_input(
                    precision_binary_model::InputIdentity::of_content(b"another input"),
                )])
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("append completed");
}

/// A project holding the large and the small namespace, unselected.
fn both() -> (Project, NamespaceId, NamespaceId) {
    let project = Project::new();
    let (large_namespace, _) = publish_unselected(&project.journal, &chained_code(LARGE_BLOCKS));
    let (small_namespace, _) = publish_unselected(&project.journal, &[0x90, 0xc3]);
    (project, large_namespace, small_namespace)
}

/// Publishes `fixture`, its certificate also reading `upstream` when one is named.
fn publish(
    journal: &Journal<impl Store>,
    fixture: NativeFixture,
    upstream: Option<NamespaceId>,
) -> PublicationOutcome {
    let capability = journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    let mut selectors = native_selectors(&fixture.qualification);
    selectors.extend(upstream.map(|namespace| ReadSelector::Upstream { namespace }));
    let reads = fixture.certificate(&snapshot, &selectors).unwrap();
    journal
        .publish_namespace_fixture(
            &capability,
            snapshot.revision(),
            fixture.claims,
            reads,
            fixture.qualification,
            &PublicationResources::builder()
                .producer(&fixture.run)
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("publication completed")
}

#[test]
fn an_unselected_current_namespace_above_a_lowered_bound_is_held_at_the_next_write() {
    let (project, large_namespace, small_namespace) = both();
    let bounds = between(&project, small_namespace, large_namespace);
    let lowered = project.reopened_with_bounds(bounds);

    append_input(&lowered);

    assert_eq!(
        state(&lowered.journal, large_namespace),
        NamespaceState::Pending {
            cause: PendingCause::RetentionBound {
                limit: RetentionLimit::EntryCount
            }
        }
    );
    assert_eq!(
        state(&lowered.journal, small_namespace),
        NamespaceState::Current,
        "the namespace that fits is not held"
    );
}

#[test]
fn an_independent_namespace_beside_a_held_one_is_replaced_and_analysed_within_the_bound() {
    let (project, large_namespace, small_namespace) = both();
    let bounds = between(&project, small_namespace, large_namespace);
    let lowered = project.reopened_with_bounds(bounds);
    append_input(&lowered);

    let outcome = publish(&lowered.journal, small(), None);

    assert!(
        matches!(
            outcome,
            PublicationOutcome::Stored { .. } | PublicationOutcome::Unchanged { .. }
        ),
        "{outcome:?}"
    );
    assert_eq!(
        state(&lowered.journal, small_namespace),
        NamespaceState::Current
    );
    assert!(matches!(
        state(&lowered.journal, large_namespace),
        NamespaceState::Pending {
            cause: PendingCause::RetentionBound { .. }
        }
    ));
}

/// Selects both namespaces, makes the large one read the small one, and then publishes the small one reading the large
/// one: a dependency cycle made by the candidate. When `held`, the large namespace is above a lowered entry count at
/// the time of the second publication, so its reads are paged from the store. Returns the states of both.
fn cycle_through(held: bool) -> (NamespaceState, NamespaceState) {
    let (project, large_namespace, small_namespace) = both();
    select_both(&project);
    publish(&project.journal, large(), Some(small_namespace));
    let project = if held {
        let bounds = between(&project, small_namespace, large_namespace);
        project.reopened_with_bounds(bounds)
    } else {
        project
    };

    publish(&project.journal, small(), Some(large_namespace));

    (
        state(&project.journal, large_namespace),
        state(&project.journal, small_namespace),
    )
}

/// Selects the large and the small namespace.
pub(super) fn select_both(project: &Project) {
    let selections = [large(), small()].map(|fixture| fixture.recipe);
    project
        .journal
        .append(
            &AppendRequest::builder()
                .attribution(person())
                .edits(Vec::new())
                .manifest_edits(
                    selections
                        .iter()
                        .map(|recipe| ManifestEdit::add_input(recipe.request.input))
                        .chain([ManifestEdit::set_selected_analysis(
                            precision_claims::SelectedAnalysisSet::new(
                                selections
                                    .iter()
                                    .map(|recipe| {
                                        precision_claims::SelectedAnalysis::builder()
                                            .namespace(recipe.namespace().unwrap())
                                            .request(recipe.request.clone())
                                            .selected_by(person())
                                            .build()
                                    })
                                    .collect(),
                            )
                            .unwrap(),
                        )])
                        .collect(),
                )
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("selection completed");
}

/// A project whose large and small namespaces are selected and read each other: both end Pending in a cycle.
pub(super) fn closed_cycle() -> (Project, NamespaceId, NamespaceId) {
    let (project, large_namespace, small_namespace) = both();
    select_both(&project);
    publish(&project.journal, large(), Some(small_namespace));
    publish(&project.journal, small(), Some(large_namespace));
    (project, large_namespace, small_namespace)
}

#[test]
fn a_candidate_with_new_reads_closes_the_cycle_the_paged_reads_of_a_held_namespace_give() {
    let loaded = cycle_through(false);
    let paged = cycle_through(true);

    for (label, (large_state, small_state)) in [("loaded", &loaded), ("paged", &paged)] {
        assert!(
            matches!(small_state, NamespaceState::Pending { cause: PendingCause::Cycle { namespaces } } if namespaces.len() == 2),
            "{label}: the candidate ends pending for the cycle it closed: {small_state:?}"
        );
        assert!(
            matches!(
                large_state,
                NamespaceState::Pending {
                    cause: PendingCause::Cycle { .. }
                }
            ),
            "{label}: the namespace on the cycle keeps the cycle, the bound does not erase it: {large_state:?}"
        );
    }
    assert_eq!(loaded, paged, "the held reads give the loaded cycle");
}

#[test]
fn a_declined_candidate_that_would_close_a_cycle_leaves_every_state_and_the_revision_unchanged() {
    let project = Project::new();
    let small_namespace = small().recipe.namespace().unwrap();
    let large_namespace = large().recipe.namespace().unwrap();
    select_held_graph_inputs(&project);
    publish(&project.journal, large(), Some(small_namespace));
    let held = entries(&project.journal, large_namespace);
    assert!(held > 1);
    let revision = project
        .journal
        .analysis_summary()
        .unwrap()
        .continue_value()
        .expect("analysis summary completed")
        .revision;
    let large_state = state(&project.journal, large_namespace);
    // The count limit equals the one namespace the catalogue holds: a second header is declined.
    let limited =
        project.reopened_with_bounds(ResourceBounds::builder().derived_cache_count(1).build());
    let usage = limited
        .journal
        .catalog_usage()
        .unwrap()
        .continue_value()
        .expect("usage completed");

    let fixture = small();
    let capability = limited
        .journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let snapshot = limited
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    let mut selectors = native_selectors(&fixture.qualification);
    selectors.push(ReadSelector::Upstream {
        namespace: large_namespace,
    });
    let reads = fixture.certificate(&snapshot, &selectors).unwrap();
    let declined = limited.journal.publish_namespace_fixture(
        &capability,
        snapshot.revision(),
        fixture.claims,
        reads,
        fixture.qualification,
        &PublicationResources::builder()
            .producer(&fixture.run)
            .build(),
    );

    assert!(
        matches!(
            declined,
            Err(precision_journal::JournalError::Derived(
                precision_journal::DerivedError::CatalogOverLimit(_)
            ))
        ),
        "the candidate adds a header beyond the count limit: {:?}",
        declined.map(|_| ())
    );
    assert_eq!(
        limited
            .journal
            .analysis_summary()
            .unwrap()
            .continue_value()
            .expect("analysis summary completed")
            .revision,
        revision,
        "the revision did not move"
    );
    assert_eq!(state(&limited.journal, large_namespace), large_state);
    assert_eq!(
        limited
            .journal
            .catalog_usage()
            .unwrap()
            .continue_value()
            .expect("usage completed"),
        usage,
        "the figures did not move"
    );
    assert_eq!(
        limited
            .journal
            .namespace_summaries_page(None, None, 16)
            .unwrap()
            .continue_value()
            .expect("summary page completed")
            .items
            .len(),
        1,
        "no state of the declined candidate was kept"
    );
}

fn select_held_graph_inputs(project: &Project) {
    let selections = [large(), small()].map(|fixture| fixture.recipe);
    project
        .journal
        .append(
            &AppendRequest::builder()
                .attribution(person())
                .edits(Vec::new())
                .manifest_edits(
                    selections
                        .iter()
                        .map(|recipe| ManifestEdit::add_input(recipe.request.input))
                        .chain([ManifestEdit::set_selected_analysis(
                            precision_claims::SelectedAnalysisSet::new(
                                selections
                                    .iter()
                                    .map(|recipe| {
                                        precision_claims::SelectedAnalysis::builder()
                                            .namespace(recipe.namespace().unwrap())
                                            .request(recipe.request.clone())
                                            .selected_by(person())
                                            .build()
                                    })
                                    .collect(),
                            )
                            .unwrap(),
                        )])
                        .collect(),
                )
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("selection completed");
}
