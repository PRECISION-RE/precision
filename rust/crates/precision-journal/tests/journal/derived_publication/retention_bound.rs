//! A namespace retained above a per-namespace bound lowered after its admission is held outside current support by a
//! cause that names the bound: the open, the reads and the canonical writes go on, the namespace is not loaded, and a
//! bound that admits it again releases it to reconstruction.

use precision_claims::{NamespaceId, SourceClass};
use precision_journal::{
    AppendRequest, DerivedError, NamespaceState, PendingCause, RetentionLimit,
};
use precision_resource_bounds::ResourceBounds;

use super::support::{call_then_memory_code, publish_native, select_request};
use crate::common::native_publication::native_fixture;
use crate::common::{Project, assert_edit, name_claim, person};

/// An entry count one below what the namespace of `project` retains, above what the dependency graph of a run charges.
fn lowered(project: &Project, namespace: NamespaceId) -> ResourceBounds {
    let summary = project
        .journal
        .namespace_summaries_page(None, None, 16)
        .unwrap()
        .continue_value()
        .expect("summary page must complete")
        .items
        .into_iter()
        .find(|summary| summary.namespace == namespace)
        .expect("the namespace has a header");
    let entries = usize::try_from(summary.claim_rows + summary.read_rows).unwrap();
    assert!(entries > 1, "the namespace must retain several entries");
    ResourceBounds::builder()
        .entry_count(u64::try_from(entries).unwrap() - 1)
        .build()
}

/// A project that selected and published the call-then-memory namespace, which holds more than one entry.
fn selected_and_published() -> (Project, NamespaceId) {
    let project = Project::new();
    let fixture = native_fixture(&call_then_memory_code());
    let namespace = fixture.recipe.namespace().unwrap();
    project
        .journal
        .append(&select_request(&fixture.recipe))
        .unwrap()
        .continue_value()
        .expect("selection must complete");
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let snapshot = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    publish_native(&project, &capability, &snapshot, fixture).unwrap();
    (project, namespace)
}

fn append_a_claim(project: &Project, address: u64) {
    project
        .journal
        .append(
            &AppendRequest::builder()
                .attribution(person())
                .edits(vec![assert_edit(&name_claim(
                    address,
                    "retention",
                    SourceClass::DebugInformation,
                ))])
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("append must complete");
}

fn state(project: &Project, namespace: NamespaceId) -> NamespaceState {
    project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete")
        .namespace_state(namespace)
        .cloned()
        .expect("the namespace has a header")
}

fn held_by_entry_count() -> NamespaceState {
    NamespaceState::Pending {
        cause: PendingCause::RetentionBound {
            limit: RetentionLimit::EntryCount,
        },
    }
}

#[test]
fn metadata_continuation_tracks_exposed_retention_limit_when_the_view_is_unchanged() {
    use precision_journal::{NamespaceMetadataPageRequest, NamespaceSource};
    use precision_resource_bounds::ScopedMemory;

    let (project, namespace) = selected_and_published();
    let summary = project
        .journal
        .namespace_summaries_page(None, None, 16)
        .unwrap()
        .continue_value()
        .expect("summary page must complete")
        .items
        .into_iter()
        .find(|summary| summary.namespace == namespace)
        .unwrap();
    let entries = summary.claim_rows + summary.read_rows;
    assert!(entries > 3);
    let project =
        project.reopened_with_bounds(ResourceBounds::builder().entry_count(entries - 1).build());
    append_a_claim(&project, 1);
    assert_eq!(state(&project, namespace), held_by_entry_count());
    let request = NamespaceMetadataPageRequest::builder()
        .source(NamespaceSource::Observed)
        .limit(1)
        .build();
    let memory = ScopedMemory::new(project.journal.bounds());
    let result = project
        .journal
        .with_namespace_metadata_page(&request, &memory, &|| Ok(()), |page| {
            Ok::<_, precision_journal::JournalError>(std::ops::ControlFlow::Continue((
                page.binding(),
                page.revision(),
            )))
        })
        .unwrap();
    let std::ops::ControlFlow::Continue(result) = result else {
        panic!("metadata page stopped")
    };
    let (binding, revision) = result.unwrap();
    drop(memory);
    let project =
        project.reopened_with_bounds(ResourceBounds::builder().entry_count(entries - 2).build());
    assert_eq!(state(&project, namespace), held_by_entry_count());
    let memory = ScopedMemory::new(project.journal.bounds());
    let next_revision = project
        .journal
        .with_namespace_metadata_page(&request, &memory, &|| Ok(()), |page| {
            Ok::<_, precision_journal::JournalError>(std::ops::ControlFlow::Continue(
                page.revision(),
            ))
        })
        .unwrap();
    let std::ops::ControlFlow::Continue(next_revision) = next_revision else {
        panic!("metadata page stopped")
    };
    let next_revision = next_revision.unwrap();
    assert_eq!(
        revision, next_revision,
        "the test isolates the exposed retention figure from the view identity"
    );
    let continuation = NamespaceMetadataPageRequest::builder()
        .source(NamespaceSource::Observed)
        .binding(binding)
        .limit(1)
        .build();
    let result =
        project
            .journal
            .with_namespace_metadata_page(&continuation, &memory, &|| Ok(()), |_| {
                Ok::<_, precision_journal::JournalError>(std::ops::ControlFlow::Continue(()))
            });
    assert!(matches!(
        result,
        Err(precision_journal::JournalError::Derived(
            DerivedError::StaleCursor
        ))
    ));
}

#[test]
fn a_selected_namespace_above_a_lowered_entry_count_is_read_without_its_parts_and_held_at_the_next_write()
 {
    let (project, namespace) = selected_and_published();
    assert_eq!(state(&project, namespace), NamespaceState::Current);
    let supported = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete")
        .current_claims()
        .len();
    assert!(supported > 0, "the selected namespace supports claims");
    let bounds = lowered(&project, namespace);
    let lowered = project.reopened_with_bounds(bounds);

    let snapshot = lowered
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let claims = snapshot.complete_catalog_for_tests().claims(namespace);
    let held_support = snapshot.current_claims().len();
    append_a_claim(&lowered, 1);

    assert!(
        matches!(claims, Err(DerivedError::ItemsNotLoaded { .. })),
        "the canonical view loads no part of the held-out namespace: {claims:?}"
    );
    assert_eq!(
        held_support, 0,
        "a namespace held out of the view supports nothing"
    );
    assert_eq!(state(&lowered, namespace), held_by_entry_count());
}

#[test]
fn a_namespace_pending_for_another_cause_is_held_by_the_bound_as_well() {
    let (project, namespace) = selected_and_published();
    let fixture = native_fixture(&call_then_memory_code());
    let capability = project
        .journal
        .register_native_producer(fixture.recipe)
        .unwrap();
    let revision = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete")
        .revision();
    project
        .journal
        .producer_pending(&capability, revision, PendingCause::ChangedReads)
        .unwrap()
        .continue_value()
        .expect("pending publication must complete");
    assert!(matches!(
        state(&project, namespace),
        NamespaceState::Pending {
            cause: PendingCause::ChangedReads
        }
    ));
    let bounds = lowered(&project, namespace);
    let lowered = project.reopened_with_bounds(bounds);

    append_a_claim(&lowered, 1);

    assert_eq!(state(&lowered, namespace), held_by_entry_count());
}

#[test]
fn a_bound_that_admits_the_namespace_again_releases_it_to_reconstruction() {
    let (project, namespace) = selected_and_published();
    let bounds = lowered(&project, namespace);
    let lowered = project.reopened_with_bounds(bounds);
    append_a_claim(&lowered, 1);
    assert_eq!(state(&lowered, namespace), held_by_entry_count());

    let raised = lowered.reopened_with_bounds(ResourceBounds::default());
    append_a_claim(&raised, 2);

    assert_eq!(
        state(&raised, namespace),
        NamespaceState::Pending {
            cause: PendingCause::ReconstructionRequired
        }
    );
}

#[test]
fn a_namespace_pending_for_a_cycle_is_not_overwritten_by_the_bound() {
    let (project, namespace) = selected_and_published();
    let fixture = native_fixture(&call_then_memory_code());
    let capability = project
        .journal
        .register_native_producer(fixture.recipe)
        .unwrap();
    let revision = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete")
        .revision();
    let cycle = PendingCause::Cycle {
        namespaces: vec![namespace],
    };
    project
        .journal
        .producer_pending(&capability, revision, cycle.clone())
        .unwrap()
        .continue_value()
        .expect("pending publication must complete");
    let bounds = lowered(&project, namespace);
    let lowered = project.reopened_with_bounds(bounds);

    append_a_claim(&lowered, 1);

    assert_eq!(
        state(&lowered, namespace),
        NamespaceState::Pending { cause: cycle },
        "a cycle is a different obligation that the bound must not erase"
    );
}

#[test]
fn a_namespace_that_fits_a_pass_memory_exactly_is_not_held_by_the_row_bytes_it_occupies() {
    let (project, namespace) = selected_and_published();
    let summary = project
        .journal
        .namespace_summaries_page(None, None, 16)
        .unwrap()
        .continue_value()
        .expect("summary page must complete")
        .items
        .into_iter()
        .find(|summary| summary.namespace == namespace)
        .expect("the namespace has a header");
    assert!(
        summary.bytes > summary.memory,
        "the rows occupy more than the parts encode to, or the test cannot tell the units apart"
    );
    let reopened = project.reopened_with_bounds(
        ResourceBounds::builder()
            .pass_memory_bytes(summary.memory)
            .build(),
    );

    append_a_claim(&reopened, 1);

    assert_eq!(state(&reopened, namespace), NamespaceState::Current);
}

#[test]
fn a_held_namespace_summary_names_the_bound_with_its_limit_and_the_measure() {
    let (project, namespace) = selected_and_published();
    let bounds = lowered(&project, namespace);
    let limit = bounds.limit(precision_resource_bounds::ResourceBound::EntryCount);
    let lowered = project.reopened_with_bounds(bounds);
    append_a_claim(&lowered, 1);

    let summary = lowered
        .journal
        .namespace_summaries_page(None, None, 16)
        .unwrap()
        .continue_value()
        .expect("summary page must complete")
        .items
        .into_iter()
        .find(|summary| summary.namespace == namespace)
        .expect("the namespace has a header");

    assert_eq!(
        summary.retention,
        Some(precision_journal::RetentionHold {
            limit: RetentionLimit::EntryCount,
            limit_value: limit,
            measure: summary.claim_rows + summary.read_rows,
        })
    );
    assert_eq!(summary.read_rows + summary.claim_rows, limit + 1);
}

#[test]
fn a_namespace_that_no_bound_holds_has_no_retention_figures() {
    let (project, namespace) = selected_and_published();
    let summary = project
        .journal
        .namespace_summaries_page(None, None, 16)
        .unwrap()
        .continue_value()
        .expect("summary page must complete")
        .items
        .into_iter()
        .find(|summary| summary.namespace == namespace)
        .expect("the namespace has a header");
    assert_eq!(summary.retention, None);
}

/// Records `cause` for the selected namespace, lowers the entry count and makes the canonical write that holds it.
fn held_while_pending_for(cause: PendingCause) -> NamespaceState {
    let (project, namespace) = selected_and_published();
    let fixture = native_fixture(&call_then_memory_code());
    let capability = project
        .journal
        .register_native_producer(fixture.recipe)
        .unwrap();
    let revision = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete")
        .revision();
    project
        .journal
        .producer_pending(&capability, revision, cause)
        .unwrap()
        .continue_value()
        .expect("pending publication must complete");
    let bounds = lowered(&project, namespace);
    let lowered = project.reopened_with_bounds(bounds);

    append_a_claim(&lowered, 1);

    state(&lowered, namespace)
}

#[test]
fn a_namespace_pending_while_it_is_invoked_is_held_by_the_bound() {
    assert_eq!(
        held_while_pending_for(PendingCause::Invoking),
        held_by_entry_count()
    );
}

#[test]
fn a_namespace_pending_for_reconstruction_is_held_by_the_bound() {
    assert_eq!(
        held_while_pending_for(PendingCause::ReconstructionRequired),
        held_by_entry_count()
    );
}

#[test]
fn an_unselected_namespace_pending_for_another_cause_is_held_by_the_bound() {
    let project = Project::new();
    let fixture = native_fixture(&call_then_memory_code());
    let namespace = fixture.recipe.namespace().unwrap();
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let snapshot = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    publish_native(&project, &capability, &snapshot, fixture).unwrap();
    let revision = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete")
        .revision();
    project
        .journal
        .producer_pending(&capability, revision, PendingCause::ChangedReads)
        .unwrap()
        .continue_value()
        .expect("pending publication must complete");
    let bounds = lowered(&project, namespace);
    let lowered = project.reopened_with_bounds(bounds);

    append_a_claim(&lowered, 1);

    assert_eq!(state(&lowered, namespace), held_by_entry_count());
}

#[test]
fn a_namespace_pending_for_drift_is_not_overwritten_by_the_bound() {
    let (project, namespace) = selected_and_published();
    let mut fixture = native_fixture(&call_then_memory_code());
    fixture.qualification.refusals.push(
        precision_claims::NativeQualificationRefusal::UnprovenRoot {
            address: precision_binary_model::VirtualAddress::new(
                precision_fixtures::SMALL_IMAGE_TEXT_ADDRESS + 0x20,
            ),
        },
    );
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let snapshot = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    publish_native(&project, &capability, &snapshot, fixture).unwrap();
    assert!(matches!(
        state(&project, namespace),
        NamespaceState::Pending {
            cause: PendingCause::Drift { .. }
        }
    ));
    let bounds = lowered(&project, namespace);
    let lowered = project.reopened_with_bounds(bounds);

    append_a_claim(&lowered, 1);

    assert!(
        matches!(
            state(&lowered, namespace),
            NamespaceState::Pending {
                cause: PendingCause::Drift { .. }
            }
        ),
        "drift is a different obligation the bound must not erase: {:?}",
        state(&lowered, namespace)
    );
}

/// The order the snapshot of `project` gives its selected scopes under a run bounded by `bounds`.
fn analysis_order(project: &Project, bounds: &ResourceBounds) -> Vec<NamespaceId> {
    use precision_pass_host::{Deadline, PassBudget, PassContext};
    use precision_resource_bounds::{BoundRole, ResourceBound, ResourceRunOwner};

    let mut declarations = PassBudget::resource_declarations();
    declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
    let owner = ResourceRunOwner::builder()
        .bounds(bounds)
        .declarations(&declarations)
        .build();
    let context = PassContext::builder()
        .resources(owner.resources())
        .deadline(Deadline::starting_now(bounds.pass_time_budget()))
        .build();
    project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete")
        .analysis_order(&mut PassBudget::new(&context))
        .unwrap()
        .continue_value()
        .expect("analysis order must complete")
}

#[test]
fn the_dependency_order_is_the_same_whether_the_reads_are_held_by_the_view_or_paged_from_the_store()
{
    use precision_claims::ReadSelector;
    let project = Project::new();
    // The provider has the larger identifier, so the id order alone would put the consumer first.
    let consumer_code = call_then_memory_code();
    let consumer = native_fixture(&consumer_code).recipe.namespace().unwrap();
    let provider_code = (0x30..=0xff)
        .map(super::support::call_then_memory_code_with_operand)
        .find(|code| native_fixture(code).recipe.namespace().unwrap() > consumer)
        .expect("some variant has the larger identifier");
    let provider = native_fixture(&provider_code).recipe.namespace().unwrap();
    super::support::publish_unselected(&project.journal, &consumer_code);
    super::support::publish_unselected(&project.journal, &provider_code);
    let recipes = [&consumer_code, &provider_code].map(|code| native_fixture(code).recipe);
    let selections = precision_claims::SelectedAnalysisSet::new(
        recipes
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
    .unwrap();
    project
        .journal
        .append(
            &AppendRequest::builder()
                .attribution(person())
                .edits(Vec::new())
                .manifest_edits(
                    recipes
                        .iter()
                        .map(|recipe| {
                            precision_journal::ManifestEdit::add_input(recipe.request.input)
                        })
                        .chain([precision_journal::ManifestEdit::set_selected_analysis(
                            selections,
                        )])
                        .collect(),
                )
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("selection must complete");
    let fixture = native_fixture(&consumer_code);
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let snapshot = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let mut selectors = super::support::native_selectors(&fixture.qualification);
    selectors.push(ReadSelector::Upstream {
        namespace: provider,
    });
    let reads = fixture.certificate(&snapshot, &selectors).unwrap();
    project
        .journal
        .publish_namespace_fixture(
            &capability,
            snapshot.revision(),
            fixture.claims,
            reads,
            fixture.qualification,
            &precision_journal::PublicationResources::builder()
                .producer(&fixture.run)
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("publication must complete");
    let loaded = analysis_order(&project, &ResourceBounds::default());
    assert_eq!(loaded, vec![provider, consumer], "the edge orders them");

    let bounds = lowered(&project, consumer);
    let lowered = project.reopened_with_bounds(bounds);
    let snapshot = lowered
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    assert!(
        matches!(
            snapshot.complete_catalog_for_tests().reads(consumer),
            Err(DerivedError::ItemsNotLoaded { .. })
        ),
        "the reads of the held consumer are left in the store"
    );

    let paged = analysis_order(&lowered, &ResourceBounds::default());

    assert_eq!(
        paged, loaded,
        "the paged reads give the edges the loaded reads give"
    );
}
