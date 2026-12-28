//! A namespace whose header the pass memory cannot validate beside namespaces it can: the first is an outcome of its
//! own, the others are served, and nothing is fenced.

use std::collections::BTreeSet;

use precision_claims::NamespaceId;
use precision_journal::{Journal, NamespaceState, UnverifiedOperation};
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use precision_store::Store as _;
use precision_store_redb::RedbStore;

use super::held_graph::closed_cycle;
use super::support::{
    attestation_unverified, call_then_memory_code_with_operand, closed, holds_a_header,
    largest_attestation_row, least_pass_memory_without, publish_fixture, publish_unselected,
};
use crate::common::{Project, stored_rows};

/// A closed project of two namespaces in a cycle and a third that is not on it.
fn cycle_and_a_plain_namespace() -> (tempfile::TempDir, [NamespaceId; 2], NamespaceId) {
    let (project, large, small) = closed_cycle();
    let (plain, _) = publish_unselected(&project.journal, &call_then_memory_code_with_operand(7));
    let Project { directory, journal } = project;
    drop(journal);
    (directory, [large, small], plain)
}

fn open_under(directory: &tempfile::TempDir, pass_memory: u64) -> Journal<RedbStore> {
    crate::common::open_journal(
        RedbStore::open(&Project::store_path(directory)).unwrap(),
        directory.path(),
        ResourceBounds::builder()
            .pass_memory_bytes(pass_memory)
            .build(),
    )
    .expect("no minimum of a namespace refuses the open")
    .continue_value()
    .expect("journal open completed")
}

fn held_view_before_limit_change(
    directory: &tempfile::TempDir,
    cyclic: &[NamespaceId; 2],
) -> (
    u64,
    precision_journal::AnalysisRevision,
    Vec<precision_journal::NamespaceUnverified>,
) {
    let cycle_headers = header_minimum(directory, cyclic);
    assert!(cycle_headers > 2);
    let first = open_under(directory, cycle_headers - 1);
    assert_eq!(header_unverified(&first), BTreeSet::from(*cyclic));
    let outcomes = first.unverified_namespaces();
    let token = first
        .namespace_summaries_page(None, None, 0)
        .unwrap()
        .continue_value()
        .expect("listing completed")
        .binding;
    (cycle_headers, token, outcomes)
}

fn assert_changed_outcome_view(
    expected: precision_journal::AnalysisRevision,
    actual: precision_journal::AnalysisRevision,
    first: &[precision_journal::NamespaceUnverified],
    second: &[precision_journal::NamespaceUnverified],
) {
    let held = |outcomes: &[precision_journal::NamespaceUnverified]| -> BTreeSet<_> {
        outcomes.iter().map(|outcome| outcome.namespace).collect()
    };
    assert_eq!(held(first), held(second));
    assert_ne!(first, second);
    assert_eq!(expected.canonical, actual.canonical);
    assert_eq!(expected.derived, actual.derived);
    assert_eq!(expected.incarnation, actual.incarnation);
    assert_ne!(expected.view, actual.view);
}

/// Namespaces whose header the open could not validate.
///
/// Such a namespace has one outcome for each measure that lacked memory.
fn header_unverified(journal: &Journal<RedbStore>) -> BTreeSet<NamespaceId> {
    journal
        .unverified_namespaces()
        .into_iter()
        .filter(|outcome| outcome.operation == UnverifiedOperation::HeaderValidation)
        .map(|outcome| outcome.namespace)
        .collect()
}

/// The pass memory the first cycle header needs and the one the attestation rows need, both measured by the open.
fn minimums(directory: &tempfile::TempDir, cyclic: &[NamespaceId; 2]) -> (u64, u64) {
    let cycle_headers = header_minimum(directory, cyclic);
    let attestation_rows = least_pass_memory_without(directory, |journal| {
        journal
            .unverified_namespaces()
            .iter()
            .any(|outcome| outcome.operation == UnverifiedOperation::AttestationRow)
    });
    (cycle_headers, attestation_rows)
}

/// The least pass memory that validates the header of one of `namespaces`: one byte below it, all are held.
fn header_minimum(directory: &tempfile::TempDir, namespaces: &[NamespaceId]) -> u64 {
    least_pass_memory_without(directory, |journal| {
        let held = header_unverified(journal);
        namespaces.iter().all(|namespace| held.contains(namespace))
    })
}

/// The least pass memory whose listing serves a second namespace: one byte below it, only one is listed.
fn second_listing_minimum(directory: &tempfile::TempDir) -> u64 {
    least_pass_memory_without(directory, |journal| {
        let page = journal
            .namespace_summaries_page(None, None, 2)
            .unwrap()
            .continue_value()
            .expect("listing completed");
        page.items.len() < 2
    })
}

/// Expects `refused` to be an outcome of `namespace` under the pass memory `limit`, and returns its operation.
///
/// Each request reads the namespace again, so the figure is the first crossing of its own read.
fn held_refusal(
    refused: &precision_journal::JournalError,
    namespace: NamespaceId,
    limit: u64,
) -> UnverifiedOperation {
    let precision_journal::JournalError::Derived(
        precision_journal::DerivedError::NamespaceUnverified { outcome },
    ) = refused
    else {
        panic!("expected an outcome of the held namespace: {refused:?}");
    };
    assert_eq!((outcome.namespace, outcome.limit), (namespace, limit));
    assert!(outcome.figure.bytes() > limit, "{outcome:?}");
    outcome.operation
}

#[test]
fn a_cycle_header_the_pass_memory_cannot_validate_is_held_and_the_plain_namespace_is_served() {
    let (directory, cyclic, plain) = cycle_and_a_plain_namespace();
    let (_, attestation_rows) = minimums(&directory, &cyclic);
    // A listing keeps less than an open beside the header it validates, so it states the lower minimum.
    let cycle_headers = second_listing_minimum(&directory);
    assert!(
        cycle_headers > attestation_rows,
        "the cycle headers need more scratch than an attestation row: {cycle_headers} {attestation_rows}"
    );
    let journal = open_under(&directory, cycle_headers - 1);

    assert_eq!(
        header_unverified(&journal),
        BTreeSet::from(cyclic),
        "the two cycle headers, and no other"
    );
    assert!(
        journal.family_isolations().is_empty(),
        "nothing is fenced: {:?}",
        journal.family_isolations()
    );
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    assert_eq!(
        snapshot.namespace_state(plain),
        Some(&NamespaceState::Current),
        "the plain namespace is served"
    );
    for namespace in cyclic {
        assert_eq!(
            snapshot.namespace_state(namespace),
            None,
            "nothing of a held header is served"
        );
    }
    let page = journal
        .namespace_summaries_page(None, None, 1)
        .unwrap()
        .continue_value()
        .expect("listing completed");
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].namespace, plain);
    assert_eq!(
        journal
            .namespace_summaries_page(Some(page.binding), Some(plain), 1)
            .unwrap()
            .continue_value()
            .expect("listing completed")
            .items,
        [] as [precision_journal::NamespaceSummary; 0]
    );
    // A point read resolves one role without the full catalogue. It reaches the item check.
    for namespace in cyclic {
        let refused = journal
            .namespace_claims_page(namespace, None, None, 1)
            .unwrap_err();
        assert_eq!(
            held_refusal(&refused, namespace, cycle_headers - 1),
            UnverifiedOperation::RowValidation
        );
    }
}

#[test]
fn a_held_header_counts_in_the_output_and_every_header_row_stays_counted() {
    let DriftedProject {
        directory, held, ..
    } = drifted_project::<2>();
    let headers = header_minimum(&directory, &held);
    let served = open_under(
        &directory,
        ResourceBounds::default().limit(ResourceBound::PassMemory),
    )
    .catalog_usage()
    .unwrap()
    .continue_value()
    .expect("catalogue usage completed");
    let held = open_under(&directory, headers - 1)
        .catalog_usage()
        .unwrap()
        .continue_value()
        .expect("catalogue usage completed");

    assert_eq!(served.header_rows(), DriftedProject::<2>::HEADER_ROWS);
    assert_eq!(
        held.header_rows(),
        DriftedProject::<2>::HEADER_ROWS,
        "a held header is still a header row the count limit judges"
    );
    assert_eq!(
        held.actual_bytes(),
        served.actual_bytes(),
        "the bytes are the bytes of the store, held or not"
    );
    assert!(
        held.output_bytes() > served.output_bytes(),
        "a held header has no state slot: its whole row is output with no reserve"
    );
}

#[test]
fn a_page_binding_changes_when_the_same_held_headers_have_a_different_limit() {
    use precision_journal::{DerivedError, JournalError};

    let (directory, cyclic, _) = cycle_and_a_plain_namespace();
    let (cycle_headers, token, first_outcomes) = held_view_before_limit_change(&directory, &cyclic);

    let second = open_under(&directory, cycle_headers - 2);
    let second_outcomes = second.unverified_namespaces();
    let fresh = second
        .namespace_summaries_page(None, None, 0)
        .unwrap()
        .continue_value()
        .expect("listing completed")
        .binding;
    assert_changed_outcome_view(token, fresh, &first_outcomes, &second_outcomes);
    assert!(matches!(
        second.namespace_summaries_page(Some(token), None, 0),
        Err(JournalError::Derived(DerivedError::StaleCursor)),
    ));
}

/// A review examines a snapshot, and its append compares the revision a listing would give.
#[test]
fn a_snapshot_and_a_listing_name_the_same_revision_beside_a_held_namespace() {
    let (several, cyclic, _) = cycle_and_a_plain_namespace();
    let headers = header_minimum(&several, &cyclic);
    let project = Project::new();
    let fixture =
        crate::common::native_publication::native_fixture_with_the_longest_attestation(&[0xc3]);
    publish_fixture(&project.journal, fixture);
    let single = closed(project);
    let row = largest_attestation_row(&single);
    let default_limit = ResourceBounds::default().limit(ResourceBound::PassMemory);
    for (directory, limits) in [
        (&several, [headers - 2, headers - 1, default_limit]),
        (&single, [row - 2, row - 1, default_limit]),
    ] {
        for limit in limits {
            let journal = open_under(directory, limit);
            let listed = journal
                .namespace_summaries_page(None, None, 0)
                .unwrap()
                .continue_value()
                .expect("listing completed")
                .binding;
            let snapshot = journal
                .arbitration_snapshot()
                .unwrap()
                .continue_value()
                .expect("snapshot completed");
            assert_eq!(snapshot.revision(), listed, "under {limit} bytes");
        }
    }
}

#[test]
fn the_recipe_walk_preserves_the_valid_selection_beside_two_held_headers() {
    use super::support::select_request;
    use crate::common::native_publication::native_fixture;

    let (project, large, small) = closed_cycle();
    let fixture = native_fixture(&call_then_memory_code_with_operand(7));
    let request = select_request(&fixture.recipe);
    let (plain, _) = publish_fixture(&project.journal, fixture);
    assert!(project.journal.append(&request).unwrap().is_continue());
    let directory = closed(project);
    let limit = second_listing_minimum(&directory) - 1;
    let journal = open_under(&directory, limit);
    let original = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .unwrap();
    assert_eq!(
        original.namespace_state(plain),
        Some(&NamespaceState::Current)
    );
    for held in [large, small] {
        assert_eq!(original.namespace_state(held), None);
    }
    let revision = original.revision();
    let listed = journal
        .namespace_summaries_page(None, None, 1)
        .unwrap()
        .continue_value()
        .unwrap();
    assert_eq!(listed.binding, revision);
    assert_eq!(listed.items[0].namespace, plain);
    let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
    assert_selection_unchanged(&journal, plain, bounds, revision);
}

/// A held item leaves metadata visible. Changing the page window must not change the refusal in the revision.
#[test]
fn all_four_readers_see_the_same_revision_and_preserve_the_valid_selection() {
    use super::support::{fixture_with_oversized_claims, select_request};
    use crate::common::native_publication::native_fixture;

    let project = Project::new();
    let fixture = native_fixture(&PLAIN_CODE);
    let request = select_request(&fixture.recipe);
    let (plain, _) = publish_fixture(&project.journal, fixture);
    let (other, _) = publish_fixture(
        &project.journal,
        fixture_with_oversized_claims(&call_then_memory_code_with_operand(7)),
    );
    assert!(project.journal.append(&request).unwrap().is_continue());
    let directory = closed(project);
    let limit = least_pass_memory_without(&directory, |journal| {
        !journal.unverified_namespaces().is_empty()
    }) - 1;
    let journal = open_under(&directory, limit);
    let refusals = journal.unverified_namespaces();
    assert!(
        refusals.iter().any(|outcome| outcome.namespace == other
            && outcome.operation == UnverifiedOperation::RowValidation
            && outcome.figure.bytes() > limit),
        "{refusals:?}"
    );
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .unwrap();
    let revision = snapshot.revision();
    let listed = journal
        .namespace_summaries_page(None, None, 2)
        .unwrap()
        .continue_value()
        .unwrap();
    assert_eq!(listed.binding, revision);
    assert!(
        listed
            .items
            .iter()
            .any(|item| item.namespace == other && item.memory > limit),
        "the other namespace would require a retention write if its rows were verified"
    );
    assert_eq!(
        listed
            .items
            .iter()
            .map(|item| item.namespace)
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([plain, other])
    );
    let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
    for size in [0, 1, 3, usize::MAX] {
        assert_visible_page(&journal, &bounds, size, revision, 2);
        let (context, _, _) = super::selected_recipes::context_under(bounds);
        assert_visible_page(&journal, &context, size, revision, 2);
        context.resources().validate_publication().unwrap();
    }
    assert_selection_unchanged(&journal, plain, bounds, revision);
    assert_reconstruction_preserves_the_other_edition(
        journal, &directory, plain, other, bounds, revision,
    );
}

/// With the native producer unavailable, the selected scope really must change.
fn assert_reconstruction_preserves_the_other_edition(
    journal: Journal<RedbStore>,
    directory: &tempfile::TempDir,
    plain: NamespaceId,
    other: NamespaceId,
    bounds: ResourceBounds,
    revision: precision_journal::AnalysisRevision,
) {
    use precision_journal::{PendingCause, PublicationOutcome};
    let (context, _, _) = super::selected_recipes::context_under(bounds);
    let result = journal
        .require_selected_reconstruction(&BTreeSet::new(), revision, &context)
        .unwrap()
        .continue_value()
        .unwrap();
    let PublicationOutcome::Stored { revision: written } = result else {
        panic!("the selected edition must become pending: {result:?}");
    };
    assert_ne!(written, revision);
    context.resources().validate_publication().unwrap();
    drop(journal);

    let reopened = open_under(directory, bounds.limit(ResourceBound::PassMemory));
    let snapshot = reopened
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .unwrap();
    assert_eq!(snapshot.revision(), written);
    assert_eq!(
        snapshot.namespace_state(plain),
        Some(&NamespaceState::Pending {
            cause: PendingCause::ReconstructionRequired,
        })
    );
    assert_eq!(
        snapshot.namespace_state(other),
        Some(&NamespaceState::Current)
    );
    assert!(
        reopened
            .unverified_namespaces()
            .iter()
            .any(|outcome| outcome.namespace == other
                && outcome.operation == UnverifiedOperation::RowValidation)
    );
}

#[test]
fn a_metadata_page_includes_no_held_header_even_with_an_unbounded_window() {
    let (project, large, small) = closed_cycle();
    let directory = closed(project);
    let limit = least_pass_memory_without(&directory, |journal| {
        journal
            .namespace_summaries_page(None, None, 1)
            .unwrap()
            .continue_value()
            .unwrap()
            .items
            .is_empty()
    }) - 1;
    let journal = open_under(&directory, limit);
    assert_eq!(header_unverified(&journal), BTreeSet::from([large, small]));
    let revision = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .unwrap()
        .revision();
    let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
    assert_visible_page(&journal, &bounds, usize::MAX, revision, 0);
    drop(journal);
    assert_sibling_cannot_change_the_view(&directory, limit);
}

/// The same available bytes are not a property of the catalogue if another reservation holds the rest.
fn assert_sibling_cannot_change_the_view(directory: &tempfile::TempDir, available: u64) {
    use precision_journal::{
        DerivedError, JournalError, NamespaceMetadataPageRequest, NamespaceSource,
    };
    use precision_resource_bounds::{ResourceBoundError, ScopedMemory};
    use std::ops::ControlFlow;

    let bounds = ResourceBounds::default();
    let limit = bounds.limit(ResourceBound::PassMemory);
    let journal = open_under(directory, limit);
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(limit - available).unwrap();
    let request = NamespaceMetadataPageRequest::builder()
        .source(NamespaceSource::Observed)
        .limit(1)
        .build();
    let refusal = journal.with_namespace_metadata_page(
        &request,
        &memory,
        &|| Ok(()),
        |_| -> Result<ControlFlow<(), ()>, JournalError> {
            panic!("a shortage in the caller must never deliver a different revision")
        },
    );
    assert!(
        matches!(
            &refusal,
            Err(JournalError::Derived(DerivedError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory, limit: ceiling, attempted
            }))) if *ceiling == limit && *attempted > limit
        ),
        "{refusal:?}"
    );
    assert_eq!(memory.retained_bytes(), sibling.retained_bytes());
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .unwrap();
    assert_visible_page(&journal, &bounds, 2, snapshot.revision(), 2);
}

fn assert_selection_unchanged(
    journal: &Journal<RedbStore>,
    plain: NamespaceId,
    bounds: ResourceBounds,
    revision: precision_journal::AnalysisRevision,
) {
    use precision_journal::{JournalError, PublicationOutcome};
    use std::ops::ControlFlow;

    let (context, _, bounds) = super::selected_recipes::context_under(bounds);
    let mut seen = Vec::new();
    let visited = journal
        .visit_selected_current_recipes(&context, |selection, _| {
            seen.push(selection.namespace);
            Ok::<_, JournalError>(ControlFlow::Continue(()))
        })
        .unwrap()
        .continue_value()
        .unwrap()
        .unwrap();
    assert_eq!(seen, vec![plain]);
    assert_eq!(visited, revision);
    context.resources().validate_publication().unwrap();
    let (writing, _, _) = super::selected_recipes::context_under(bounds);
    let outcome = journal
        .require_selected_reconstruction(&BTreeSet::from([plain]), visited, &writing)
        .unwrap()
        .continue_value()
        .unwrap();
    assert!(
        matches!(outcome, PublicationOutcome::Unchanged { revision: actual } if actual == revision),
        "{outcome:?}"
    );
    writing.resources().validate_publication().unwrap();
    let reread = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .unwrap();
    assert_eq!(
        reread.namespace_state(plain),
        Some(&NamespaceState::Current)
    );
}

fn assert_visible_page(
    journal: &Journal<RedbStore>,
    bounds: &impl precision_resource_bounds::ResourceAdmission<
        Error: Into<precision_journal::DerivedError>,
    >,
    limit: usize,
    expected: precision_journal::AnalysisRevision,
    available: usize,
) {
    use precision_journal::{JournalError, NamespaceMetadataPageRequest, NamespaceSource};
    use precision_resource_bounds::ScopedMemory;
    use std::ops::ControlFlow;

    let memory = ScopedMemory::new(bounds);
    let request = NamespaceMetadataPageRequest::builder()
        .source(NamespaceSource::Observed)
        .limit(limit)
        .build();
    let page = journal
        .with_namespace_metadata_page(&request, &memory, &|| Ok(()), |page| {
            Ok::<_, JournalError>(ControlFlow::Continue((page.revision(), page.len())))
        })
        .unwrap_or_else(|cause| panic!("metadata page of {limit} positions: {cause:?}"))
        .continue_value()
        .unwrap()
        .unwrap();
    assert_eq!(page, (expected, limit.min(available)));
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn a_conflict_review_refuses_a_changed_full_outcome_view_before_any_write() {
    use crate::common::{assert_edit, input, name_claim, person};
    use precision_claims::SourceClass;
    use precision_journal::{AppendRequest, JournalError, ManifestEdit};

    let (directory, cyclic, _) = cycle_and_a_plain_namespace();
    let journal = crate::common::open_journal(
        RedbStore::open(&Project::store_path(&directory)).unwrap(),
        directory.path(),
        ResourceBounds::default(),
    )
    .unwrap()
    .continue_value()
    .expect("journal open completed");
    let project = Project { directory, journal };
    project
        .journal
        .append(
            &AppendRequest::builder()
                .attribution(person())
                .edits(
                    [
                        name_claim(0x1000, "first", SourceClass::DebugInformation),
                        name_claim(0x1000, "second", SourceClass::DebugInformation),
                    ]
                    .iter()
                    .map(assert_edit)
                    .collect(),
                )
                .manifest_edits(vec![ManifestEdit::add_input(input())])
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("append completed");
    let review = crate::review_support::current_review(&project);
    let Project { directory, journal } = project;
    drop(journal);
    let (cycle_headers, expected, first_outcomes) =
        held_view_before_limit_change(&directory, &cyclic);
    let before = stored_rows(&directory);
    let second = open_under(&directory, cycle_headers - 2);
    let actual = second
        .namespace_summaries_page(None, None, 0)
        .unwrap()
        .continue_value()
        .expect("listing completed")
        .binding;
    let second_outcomes = second.unverified_namespaces();
    assert_changed_outcome_view(expected, actual, &first_outcomes, &second_outcomes);
    let refused = second
        .append(
            &AppendRequest::builder()
                .attribution(person())
                .edits(Vec::new())
                .reviews(vec![review])
                .expected_analysis_revision(expected)
                .build(),
        )
        .unwrap_err();
    let JournalError::AnalysisViewChanged(conflict) = refused else {
        panic!("expected the typed revision conflict, got {refused:?}");
    };
    assert_eq!(conflict.expected, expected);
    assert_eq!(conflict.actual, actual);
    drop(second);
    assert_eq!(stored_rows(&directory), before);
}

#[test]
fn damage_beside_a_held_header_is_fenced_and_the_held_namespace_is_neither_fenced_nor_lost() {
    use precision_store::{StoreWriter as _, TableName};
    let DriftedProject {
        directory,
        plain,
        held,
        ..
    } = drifted_project::<2>();
    let headers = header_minimum(&directory, &held);
    {
        let store = RedbStore::open(&Project::store_path(&directory)).unwrap();
        let mut writer = store.write().unwrap();
        writer
            .put(
                TableName::new("derived-namespaces-g1").unwrap(),
                plain.identity().digest().as_slice(),
                b"a header that does not decode",
            )
            .unwrap();
        writer.commit().unwrap();
    }

    let journal = open_under(&directory, headers - 1);

    let isolations = journal.family_isolations();
    assert_eq!(isolations.len(), 1);
    let fenced: Vec<NamespaceId> = isolations[0]
        .fenced
        .iter()
        .map(|fencing| fencing.namespace)
        .collect();
    assert_eq!(fenced, vec![plain], "the damaged namespace alone is fenced");
    assert_eq!(
        header_unverified(&journal),
        BTreeSet::from(held),
        "the held headers are still held after the isolation"
    );
    let outcomes = journal.unverified_namespaces();
    assert_eq!(
        outcomes
            .iter()
            .map(|outcome| outcome.namespace)
            .collect::<BTreeSet<_>>(),
        BTreeSet::from(held),
        "only the requested namespaces are held by the isolating open"
    );
    for outcome in outcomes {
        assert_eq!(outcome.limit, headers - 1);
        assert!(outcome.figure.bytes() >= headers);
    }
}

#[test]
fn an_ordinal_gap_inside_a_held_namespace_is_fenced() {
    use super::counting_store::{EDITION_SOURCE_KEY_LENGTH, READ_KIND_TAG};
    use precision_store::{StoreRead as _, StoreWriter as _, TableName};

    let DriftedProject {
        directory,
        plain,
        held,
        ..
    } = drifted_project::<2>();
    let headers = header_minimum(&directory, &held);
    let [damaged, undamaged] = held;
    {
        let store = RedbStore::open(&Project::store_path(&directory)).unwrap();
        let mut writer = store.write().unwrap();
        let items = TableName::new("derived-items-g1").unwrap();
        let identity = damaged.identity();
        let prefix = identity.digest().as_slice();
        let row = writer
            .scan_from(items, prefix, usize::MAX)
            .unwrap()
            .into_iter()
            .find(|row| {
                row.key().starts_with(prefix)
                    && row.key().get(EDITION_SOURCE_KEY_LENGTH) == Some(&READ_KIND_TAG)
            })
            .expect("the held namespace has a read row");
        let mut key = row.key()[..=EDITION_SOURCE_KEY_LENGTH].to_vec();
        key.extend_from_slice(&100_u64.to_be_bytes());
        writer.delete(items, row.key()).unwrap();
        writer.put(items, &key, row.value()).unwrap();
        writer.commit().unwrap();
    }
    let journal = open_under(&directory, headers - 1);
    let isolations = journal.family_isolations();
    assert_eq!(isolations.len(), 1);
    assert_eq!(isolations[0].fenced.len(), 1);
    assert_eq!(isolations[0].fenced[0].namespace, damaged);
    let cause = isolations[0].fenced[0].cause.as_ref();
    let precision_journal::JournalError::Derived(precision_journal::DerivedError::StoredRow(
        source,
    )) = cause
    else {
        panic!("a gap between the ordinals was required: {cause:?}");
    };
    assert_eq!(source.to_string(), "Read item ordinal is 100; expected 0");
    drop(journal);
    // The next open keeps no isolation report beside the headers it validates.
    let journal = open_under(&directory, headers - 1);
    assert_eq!(header_unverified(&journal), BTreeSet::from([undamaged]));
    assert_eq!(
        journal
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot completed")
            .namespace_state(plain),
        Some(&NamespaceState::Current)
    );
}

#[test]
fn an_independent_state_write_preserves_the_count_of_held_headers() {
    let DriftedProject {
        directory,
        plain,
        held,
        ..
    } = drifted_project::<2>();
    let headers = header_minimum(&directory, &held);
    let journal = open_under(&directory, headers - 1);
    let fixture = crate::common::native_publication::native_fixture(&PLAIN_CODE);
    assert_eq!(fixture.recipe.namespace().unwrap(), plain);
    let capability = journal.register_native_producer(fixture.recipe).unwrap();
    let outcome = journal
        .producer_pending(
            &capability,
            journal
                .arbitration_snapshot()
                .unwrap()
                .continue_value()
                .expect("snapshot completed")
                .revision(),
            precision_journal::PendingCause::Invoking,
        )
        .unwrap()
        .continue_value()
        .expect("pending publication completed");
    assert!(matches!(
        outcome,
        precision_journal::PublicationOutcome::Stored { .. }
    ));
    assert_eq!(
        journal
            .catalog_usage()
            .unwrap()
            .continue_value()
            .expect("catalogue usage completed")
            .header_rows(),
        DriftedProject::<2>::HEADER_ROWS
    );
    drop(journal);
    let reopened = open_under(&directory, headers - 1);
    assert_eq!(
        reopened
            .catalog_usage()
            .unwrap()
            .continue_value()
            .expect("catalogue usage completed")
            .header_rows(),
        DriftedProject::<2>::HEADER_ROWS
    );
    assert_eq!(header_unverified(&reopened), BTreeSet::from(held));
}

/// Code of the namespace whose header stays readable beside the drifted ones.
const PLAIN_CODE: [u8; 2] = [0x90, 0xc3];

/// A closed project of a plain namespace and `HELD` ones that drifted from their confirmed productions.
struct DriftedProject<const HELD: usize> {
    directory: tempfile::TempDir,
    plain: NamespaceId,
    held: [NamespaceId; HELD],
    states: [NamespaceState; HELD],
}

impl<const HELD: usize> DriftedProject<HELD> {
    /// Header rows of the project: one of the plain namespace, two of each drifted one.
    const HEADER_ROWS: u64 = 1 + 2 * HELD as u64;
}

/// The confirmed production of the drifted namespace at `index`.
///
/// The length of its package name makes its header take more pass memory than an operation on another namespace.
fn drifted_fixture(index: usize) -> crate::common::native_publication::NativeFixture {
    const FIRST_OPERAND: usize = 7;

    let operand = u8::try_from(FIRST_OPERAND + index).expect("a test holds a few namespaces");
    crate::common::native_publication::native_fixture_of_package(
        &call_then_memory_code_with_operand(operand),
        &format!("journal-held-fixture-{}", "phase\\".repeat(568)),
    )
}

fn drifted_project<const HELD: usize>() -> DriftedProject<HELD> {
    use precision_binary_model::VirtualAddress;
    use precision_claims::NativeQualificationRefusal;
    use precision_journal::{PendingCause, PublicationOutcome};

    use super::support::{publish_fixture_outcome, select_every_request};
    use crate::common::native_publication::native_fixture;
    use crate::common::person;

    let indexes: [usize; HELD] = std::array::from_fn(|index| index);
    let project = Project::new();
    let (plain, _) = publish_fixture(&project.journal, native_fixture(&PLAIN_CODE));
    let held = indexes.map(|index| publish_fixture(&project.journal, drifted_fixture(index)).0);
    let recipes = indexes.map(|index| drifted_fixture(index).recipe);
    let selection = select_every_request(&recipes.each_ref(), &person());
    project
        .journal
        .append(&selection)
        .unwrap()
        .continue_value()
        .expect("selection completed");
    let states = indexes.map(|index| {
        let mut candidate = drifted_fixture(index);
        candidate
            .qualification
            .refusals
            .push(NativeQualificationRefusal::UnprovenRoot {
                address: VirtualAddress::new(precision_fixtures::SMALL_IMAGE_TEXT_ADDRESS + 0x20),
            });
        let (namespace, _, drift) = publish_fixture_outcome(&project.journal, candidate);
        assert_eq!(namespace, held[index]);
        assert!(
            matches!(drift, PublicationOutcome::Excluded { .. }),
            "{drift:?}"
        );
        let snapshot = project
            .journal
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("drift snapshot");
        let state = snapshot
            .namespace_state(namespace)
            .expect("a drifted header is visible")
            .clone();
        let NamespaceState::Pending {
            cause:
                PendingCause::Drift {
                    confirmed,
                    observed,
                },
        } = &state
        else {
            panic!("distinct immutable held productions expected, got {state:?}");
        };
        assert_ne!(confirmed, observed);
        state
    });
    DriftedProject {
        directory: closed(project),
        plain,
        held,
        states,
    }
}

/// Rows of `namespace` in each table of the first family generation.
fn rows_of(
    directory: &tempfile::TempDir,
    namespace: NamespaceId,
) -> [Vec<precision_store::KeyValue>; 5] {
    use super::counting_store::NAMESPACE_DIGEST_LENGTH;

    let tables = stored_rows(directory);
    [
        ("derived-namespaces-g1", Some(0)),
        ("derived-items-g1", Some(0)),
        ("derived-attestations-g1", Some(0)),
        ("derived-owners-g1", Some(NAMESPACE_DIGEST_LENGTH)),
        ("derived-elements-g1", None),
    ]
    .map(|(table, offset)| {
        let rows: Vec<_> = tables[table]
            .iter()
            .filter(|row| {
                let offset =
                    offset.unwrap_or_else(|| row.key().len() - 3 * NAMESPACE_DIGEST_LENGTH);
                &row.key()[offset..offset + NAMESPACE_DIGEST_LENGTH]
                    == namespace.identity().digest()
            })
            .cloned()
            .collect();
        assert!(!rows.is_empty(), "missing held bytes in {table}");
        rows
    })
}

fn append_claim_and_manifest(journal: &Journal<RedbStore>) {
    use crate::common::{assert_edit, attribution, input, name_claim};
    use precision_attribution::TrackingLevel;
    use precision_claims::SourceClass;
    use precision_journal::{AppendRequest, ManifestEdit};

    let previous = journal.last_sequence().unwrap();
    let author = attribution(TrackingLevel::Complete, "cli", "op");
    let claim = journal
        .append(
            &AppendRequest::builder()
                .attribution(author.clone())
                .edits(vec![assert_edit(&name_claim(
                    1,
                    "a",
                    SourceClass::DebugInformation,
                ))])
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("independent claim append completed");
    let sequence = claim.sequence().expect("the independent claim was stored");
    assert!(sequence > previous);
    // Each independent change has its own canonical entry under this opening limit.
    let manifest = journal
        .append(
            &AppendRequest::builder()
                .attribution(author)
                .edits(Vec::new())
                .manifest_edits(vec![ManifestEdit::add_input(input())])
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("independent manifest append completed");
    assert!(manifest.sequence().is_some_and(|next| next > sequence));
}

fn publish_beside_held_header(
    journal: &Journal<RedbStore>,
    plain: NamespaceId,
    held: [NamespaceId; 1],
) {
    use crate::common::native_publication::native_fixture;
    use precision_journal::{PendingCause, PublicationOutcome};

    let next = native_fixture(&PLAIN_CODE);
    let observer = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_test_writer()
        .with_max_level(tracing::Level::DEBUG)
        .finish();
    let _trace = tracing::subscriber::set_default(observer);
    let capability = journal
        .register_native_producer(next.recipe.clone())
        .unwrap();
    let revision = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot after append")
        .revision();
    let pending = journal
        .producer_pending(&capability, revision, PendingCause::Invoking)
        .unwrap()
        .continue_value()
        .expect("independent pending publication completed");
    let PublicationOutcome::Stored {
        revision: pending_revision,
    } = pending
    else {
        panic!("independent pending publication returned {pending:?}");
    };
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("pending snapshot");
    assert_eq!(snapshot.revision(), pending_revision);
    assert_eq!(
        snapshot.namespace_state(plain),
        Some(&NamespaceState::Pending {
            cause: PendingCause::Invoking
        })
    );
    assert_eq!(
        held.map(|namespace| snapshot.namespace_state(namespace)),
        [None]
    );
    drop(snapshot);
    assert_eq!(publish_fixture(journal, next).0, plain);
}

#[test]
fn an_independent_append_and_publication_preserve_both_productions_of_a_held_header() {
    let DriftedProject {
        directory,
        plain,
        held,
        states,
    } = drifted_project::<1>();
    let held_minimum = header_minimum(&directory, &held);
    let plain_minimum = least_pass_memory_without(&directory, |journal| {
        header_unverified(journal).contains(&plain)
    });
    assert!(
        plain_minimum < held_minimum,
        "plain header at {plain_minimum}, drifted header at {held_minimum}"
    );
    let limit = held_minimum - 1;

    let held_rows = || held.map(|namespace| rows_of(&directory, namespace));
    let before = held_rows();
    for [headers, _, attestations, ..] in &before {
        assert_eq!(
            headers.len(),
            3,
            "one control and two distinct production rows"
        );
        assert_eq!(
            attestations.len(),
            2,
            "each production has its own attestation row"
        );
    }

    let assert_held = |journal: &Journal<RedbStore>| {
        assert_eq!(header_unverified(journal), BTreeSet::from(held));
        assert!(journal.family_isolations().is_empty());
        let snapshot = journal
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("held snapshot");
        assert_eq!(
            snapshot.namespace_state(plain),
            Some(&NamespaceState::Current)
        );
        assert_eq!(
            held.map(|namespace| snapshot.namespace_state(namespace)),
            [None]
        );
        let usage = journal
            .catalog_usage()
            .unwrap()
            .continue_value()
            .expect("catalogue usage");
        assert_eq!(usage.namespaces, 2);
        assert_eq!(usage.header_rows(), DriftedProject::<1>::HEADER_ROWS);
    };
    let journal = open_under(&directory, limit);
    assert_held(&journal);
    append_claim_and_manifest(&journal);
    drop(journal);
    assert_eq!(held_rows(), before);

    let journal = open_under(&directory, limit);
    publish_beside_held_header(&journal, plain, held);
    assert_held(&journal);
    drop(journal);
    assert_eq!(held_rows(), before);

    let reopened = open_under(&directory, limit);
    assert_held(&reopened);
    drop(reopened);
    assert_eq!(held_rows(), before);

    let original_limit = ResourceBounds::default().limit(ResourceBound::PassMemory);
    let verified = open_under(&directory, original_limit);
    assert_eq!(
        verified.unverified_namespaces(),
        [] as [precision_journal::NamespaceUnverified; 0]
    );
    assert!(verified.family_isolations().is_empty());
    let snapshot = verified
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("verified snapshot");
    assert_eq!(
        held.map(|namespace| snapshot.namespace_state(namespace)),
        states.each_ref().map(Some)
    );
    assert_eq!(
        snapshot.namespace_state(plain),
        Some(&NamespaceState::Current)
    );
}

#[test]
fn an_explicit_pending_write_to_a_held_header_returns_its_full_outcome() {
    use precision_journal::PendingCause;

    let DriftedProject {
        directory, held, ..
    } = drifted_project::<2>();
    let headers = header_minimum(&directory, &held);
    let original_rows = stored_rows(&directory);
    let journal = open_under(&directory, headers - 1);
    let fixture = drifted_fixture(0);
    let namespace = fixture.recipe.namespace().unwrap();
    assert_eq!(held[0], namespace);
    let capability = journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    let revision = snapshot.revision();
    let reads = fixture.certificate(&snapshot, &[]).unwrap();
    let usage = journal
        .catalog_usage()
        .unwrap()
        .continue_value()
        .expect("catalogue usage completed");
    let refused = journal
        .producer_pending(&capability, revision, PendingCause::Invoking)
        .unwrap_err();
    assert_eq!(
        held_refusal(&refused, namespace, headers - 1),
        UnverifiedOperation::HeaderValidation
    );
    let refused = journal
        .publish_namespace_fixture(
            &capability,
            revision,
            fixture.claims,
            reads,
            fixture.qualification,
            &precision_journal::PublicationResources::builder()
                .producer(&fixture.run)
                .build(),
        )
        .unwrap_err();
    assert_eq!(
        held_refusal(&refused, namespace, headers - 1),
        UnverifiedOperation::HeaderValidation
    );
    assert_eq!(
        journal
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot completed")
            .revision(),
        revision
    );
    assert_eq!(
        journal
            .catalog_usage()
            .unwrap()
            .continue_value()
            .expect("catalogue usage completed"),
        usage
    );
    drop(journal);
    assert_eq!(stored_rows(&directory), original_rows);
    let reopened = open_under(&directory, headers - 1);
    assert_eq!(
        reopened
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot completed")
            .revision(),
        revision
    );
    assert_eq!(header_unverified(&reopened), BTreeSet::from(held));
}

#[test]
fn an_attestation_held_namespace_is_skipped_by_pages_and_refused_by_point_reads() {
    let project = Project::new();
    // Use the same input as the row admission tests. Its header fits at the row boundary.
    let fixture = crate::common::native_publication::native_fixture_with_the_longest_attestation(
        &super::support::call_then_memory_code(),
    );
    let (namespace, _) = publish_fixture(&project.journal, fixture);
    let directory = closed(project);
    let limit = largest_attestation_row(&directory) - 1;
    let original = stored_rows(&directory);
    let journal = open_under(&directory, limit);
    let outcomes = journal.unverified_namespaces();
    let expected = precision_journal::NamespaceUnverified {
        namespace,
        operation: UnverifiedOperation::AttestationRow,
        limit,
        figure: precision_journal::UnverifiedFigure::Exact(limit + 1),
    };
    assert!(
        !holds_a_header(&journal),
        "the header should fit at {limit} bytes: {outcomes:?}"
    );
    assert_eq!(attestation_unverified(&journal), vec![expected]);
    assert!(
        outcomes
            .iter()
            .all(|outcome| outcome.namespace == namespace)
    );
    assert_eq!(
        journal
            .namespace_summaries_page(None, None, 1)
            .unwrap()
            .continue_value()
            .expect("listing completed")
            .items,
        [] as [precision_journal::NamespaceSummary; 0]
    );
    assert!(
        matches!(journal.namespace_claims_page(namespace, None, None, 1),
        Err(precision_journal::JournalError::Derived(precision_journal::DerivedError::NamespaceUnverified { outcome })) if outcomes.contains(&outcome))
    );
    drop(journal);
    assert_eq!(stored_rows(&directory), original);
    assert_eq!(
        attestation_unverified(&open_under(&directory, limit + 1)),
        []
    );
}

#[test]
fn other_validation_costs_never_hide_the_exact_attestation_refusal() {
    // Even a single return can require a header check above the row boundary.
    let project = Project::new();
    let fixture =
        crate::common::native_publication::native_fixture_with_the_longest_attestation(&[0xc3]);
    let (namespace, _) = publish_fixture(&project.journal, fixture);
    let directory = closed(project);
    let bytes = largest_attestation_row(&directory);
    let journal = open_under(&directory, bytes - 1);
    assert_eq!(
        attestation_unverified(&journal),
        [precision_journal::NamespaceUnverified {
            namespace,
            operation: UnverifiedOperation::AttestationRow,
            limit: bytes - 1,
            figure: precision_journal::UnverifiedFigure::Exact(bytes),
        }]
    );
    let outcomes = journal.unverified_namespaces();
    assert!(
        matches!(journal.namespace_claims_page(namespace, None, None, 1),
        Err(precision_journal::JournalError::Derived(precision_journal::DerivedError::NamespaceUnverified { outcome })) if outcomes.contains(&outcome))
    );
    drop(journal);
    assert_eq!(attestation_unverified(&open_under(&directory, bytes)), []);
}

#[test]
fn an_empty_project_opens_at_its_measured_minimum_without_copying_or_isolating_the_root() {
    use super::counting_store::{CountingStore, any_row_read};
    use precision_journal::{DerivedError, JournalError};
    use precision_resource_bounds::ResourceBoundError;
    use precision_store::TableName;

    let directory = closed(Project::new());
    let original = stored_rows(&directory);
    let minimum = least_pass_memory_without(&directory, |_| false);
    let root = TableName::new("derived-catalog-g1").unwrap();
    for limit in [minimum - 1, minimum] {
        let store = CountingStore::open(&Project::store_path(&directory)).unwrap();
        let copies = store.copied_rows.clone();
        let reads = store.read_keys.clone();
        let result = crate::common::open_journal(
            store,
            directory.path(),
            ResourceBounds::builder().pass_memory_bytes(limit).build(),
        );
        if limit == minimum {
            let journal = result.unwrap().continue_value().expect("open completed");
            assert!(any_row_read(&reads, root));
            assert!(journal.family_isolations().is_empty());
        } else {
            assert!(matches!(
                result.unwrap_err(),
                JournalError::Derived(DerivedError::Bound(ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit: configured,
                    attempted,
                })) if (configured, attempted) == (limit, minimum)
            ));
        }
        assert!(
            copies
                .lock()
                .unwrap()
                .iter()
                .all(|(table, _, _)| table != root.as_str())
        );
        assert_eq!(stored_rows(&directory), original);
    }
}
