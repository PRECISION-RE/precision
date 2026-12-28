//! A namespace held above a per-namespace bound is never loaded whole: the explicit publication that targets it and
//! the confirmation of its drift compare its header and stream its rows, and read none of its claim or qualification
//! rows into the catalogue view.

use std::collections::BTreeSet;

use precision_binary_model::VirtualAddress;
use precision_claims::{NamespaceId, NativeQualificationRefusal};
use precision_journal::{
    AppendOutcome, AppendRequest, DerivedError, Journal, JournalError, NamespaceState,
    PendingCause, PublicationOutcome, PublicationResources, RetentionLimit,
};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_store::Store;
use precision_store_redb::RedbStore;

use super::counting_store::{
    CLAIM_KIND_TAG, CopiedRows, CountingStore, READ_KIND_TAG, REFERENCE_KIND_TAG, REFUSAL_KIND_TAG,
    RETURN_QUERY_KIND_TAG, RETURN_READ_KIND_TAG, ReadKeys, item_kind_tags_copied,
    item_kind_tags_materialized, item_kind_tags_read,
};
use super::support::{call_then_memory_code, native_selectors, select_request};
use crate::common::native_publication::native_fixture_with_returns;
use crate::common::{Project, person};

/// The namespace of the native fixture of `code`.
fn namespace_of(code: &[u8]) -> NamespaceId {
    native_fixture_with_returns(code, &BTreeSet::new())
        .recipe
        .namespace()
        .unwrap()
}

/// Publishes the native fixture of `code`, with one unproven-root refusal added when `drifted` is set, and returns
/// what the journal answers.
fn try_publish<S: Store>(
    journal: &Journal<S>,
    code: &[u8],
    drifted: bool,
) -> Result<PublicationOutcome, JournalError> {
    let mut fixture = native_fixture_with_returns(code, &BTreeSet::new());
    if drifted {
        fixture
            .qualification
            .refusals
            .push(NativeQualificationRefusal::UnprovenRoot {
                address: VirtualAddress::new(precision_fixtures::SMALL_IMAGE_TEXT_ADDRESS + 0x20),
            });
    }
    let capability = journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("source operation completed");
    let reads = fixture.certificate(&snapshot, &native_selectors(&fixture.qualification))?;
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
        .map(|outcome| outcome.continue_value().expect("publication completed"))
}

/// A project that published and selected the fixture, reopened on a counting store under a bound one entry below
/// what the namespace retains.
struct Held {
    journal: Journal<CountingStore>,
    read_keys: ReadKeys,
    copied_rows: CopiedRows,
    namespace: NamespaceId,
    claims: usize,
    _directory: tempfile::TempDir,
}

fn held(code: &[u8], prepare: impl FnOnce(&Journal<RedbStore>)) -> Held {
    let project = Project::new();
    let namespace = namespace_of(code);
    try_publish(&project.journal, code, false).unwrap();
    project
        .journal
        .append(&select_request(
            &native_fixture_with_returns(code, &BTreeSet::new()).recipe,
        ))
        .unwrap()
        .continue_value()
        .expect("selection completed");
    prepare(&project.journal);
    let snapshot = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("source operation completed");
    let catalog = snapshot.complete_catalog_for_tests();
    let claims = catalog.claims(namespace).unwrap().map_or(0, <[_]>::len);
    let entries = claims
        + catalog
            .reads(namespace)
            .unwrap()
            .map_or(0, |reads| reads.observations().len());
    assert!(claims > 1, "the fixture must hold several claim rows");
    let bounds = ResourceBounds::builder()
        .entry_count(u64::try_from(entries).unwrap() - 1)
        .build();
    drop(snapshot);
    let Project { directory, journal } = project;
    drop(journal);
    let store = CountingStore::open(&Project::store_path(&directory)).unwrap();
    let read_keys = store.read_keys.clone();
    let copied_rows = store.copied_rows.clone();
    let journal = crate::common::open_journal(store, directory.path(), bounds)
        .unwrap()
        .continue_value()
        .expect("source operation completed");
    read_keys.lock().unwrap().clear();
    Held {
        journal,
        read_keys,
        copied_rows,
        namespace,
        claims,
        _directory: directory,
    }
}

fn assert_held_items_not_materialized(
    held: &Held,
    keys: &[Vec<u8>],
    parts: &[(NamespaceId, bool, bool, bool)],
) {
    let digest = held.namespace.identity().digest().to_vec();
    let materialized = item_kind_tags_materialized(keys, &digest);
    let copied = item_kind_tags_copied(&held.copied_rows, &digest);
    for forbidden in [
        CLAIM_KIND_TAG,
        REFERENCE_KIND_TAG,
        RETURN_READ_KIND_TAG,
        RETURN_QUERY_KIND_TAG,
        REFUSAL_KIND_TAG,
    ] {
        assert!(
            !materialized.contains(&forbidden),
            "held result materialized kind {forbidden}: {materialized:?}"
        );
        assert!(
            !copied.contains(&forbidden),
            "held backend copied kind {forbidden}: {copied:?}"
        );
    }
    assert!(
        parts
            .iter()
            .any(|(namespace, _, _, _)| *namespace == held.namespace)
    );
    assert!(
        parts
            .iter()
            .filter(|(namespace, _, _, _)| *namespace == held.namespace)
            .all(|(_, claims, _, qualification)| !claims && !qualification)
    );
    let snapshot = held
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("source operation completed");
    let namespace = &snapshot.complete_catalog_for_tests().namespaces[&held.namespace];
    assert!(namespace.claims().is_none());
    assert!(namespace.qualification().is_none());
}

#[test]
fn the_item_copy_observer_distinguishes_borrowed_and_owned_reads() {
    use precision_store::{StoreRead, TableName};
    use std::ops::ControlFlow;

    let held = held(&call_then_memory_code(), |_| {});
    held.read_keys.lock().unwrap().clear();
    held.journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("source operation completed");
    let digest = held.namespace.identity().digest().to_vec();
    let key = held
        .read_keys
        .lock()
        .unwrap()
        .iter()
        .find(|(table, key)| {
            table == "derived-items-g1"
                && key.starts_with(&digest)
                && key.get(super::counting_store::EDITION_SOURCE_KEY_LENGTH)
                    == Some(&CLAIM_KIND_TAG)
        })
        .map(|(_, key)| key.clone())
        .expect("actual held claim row");
    held.read_keys.lock().unwrap().clear();
    held.copied_rows.lock().unwrap().clear();
    held.journal
        .with_store_read_for_tests(|reader| {
            let table = TableName::new("derived-items-g1").unwrap();
            reader
                .visit(table, &key, &mut |_, _| ControlFlow::Continue(()))
                .unwrap();
            assert!(held.copied_rows.lock().unwrap().is_empty());
            assert!(reader.get(table, &key).unwrap().is_some());
            let scan = reader.scan_from(table, &key, 1).unwrap();
            assert_eq!(scan[0].key(), key);
            let last = reader.last(table).unwrap().unwrap();
            let copies = held.copied_rows.lock().unwrap();
            assert!(
                copies
                    .iter()
                    .filter(|(_, recorded, _)| recorded == &key)
                    .count()
                    >= 2
            );
            assert!(copies.iter().any(|(_, recorded, _)| recorded == last.key()));
        })
        .unwrap();
    assert!(item_kind_tags_read(&held.read_keys, &digest).contains(&CLAIM_KIND_TAG));
}

#[test]
fn the_materialization_observer_reaches_loaded_claim_and_qualification_results() {
    let project = Project::new();
    let code = call_then_memory_code();
    try_publish(&project.journal, &code, false).unwrap();
    let namespace = namespace_of(&code);
    let (outcome, materialized, parts) =
        precision_journal::item_materialization_probe::capture(|| {
            try_publish(&project.journal, &code, false)
        });
    outcome.unwrap();
    let tags = item_kind_tags_materialized(&materialized, namespace.identity().digest());
    assert!(
        parts
            .iter()
            .any(|(named, claims, _, qualification)| *named == namespace
                && *claims
                && *qualification)
    );
    for required in [
        CLAIM_KIND_TAG,
        REFERENCE_KIND_TAG,
        RETURN_READ_KIND_TAG,
        RETURN_QUERY_KIND_TAG,
    ] {
        assert!(
            tags.contains(&required),
            "loaded kind {required} was not observed: {tags:?}"
        );
    }
}

#[test]
fn a_drift_confirmation_of_a_namespace_above_a_lowered_bound_reads_neither_its_claims_nor_its_qualification()
 {
    let code = call_then_memory_code();
    let held = held(&code, |journal| {
        try_publish(journal, &code, true).unwrap();
    });
    let state = held
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed")
        .namespace_state(held.namespace)
        .cloned();
    assert!(
        matches!(
            state,
            Some(NamespaceState::Pending {
                cause: PendingCause::Drift { .. }
            })
        ),
        "the drift is kept above the bound: {state:?}"
    );
    held.read_keys.lock().unwrap().clear();
    held.copied_rows.lock().unwrap().clear();

    let (outcome, materialized, parts) =
        precision_journal::item_materialization_probe::capture(|| {
            held.journal.append(
                &AppendRequest::builder()
                    .attribution(person())
                    .edits(Vec::new())
                    .drift_confirmations(vec![held.namespace])
                    .build(),
            )
        });

    assert!(
        matches!(
            outcome,
            Ok(std::ops::ControlFlow::Continue(
                AppendOutcome::Committed { .. }
            ))
        ),
        "a lowered old namespace alone must not refuse the confirmation: {outcome:?}"
    );
    let digest = held.namespace.identity().digest().to_vec();
    let read_tags = item_kind_tags_read(&held.read_keys, &digest);
    assert_eq!(
        read_tags,
        [
            CLAIM_KIND_TAG,
            READ_KIND_TAG,
            REFERENCE_KIND_TAG,
            RETURN_READ_KIND_TAG,
            RETURN_QUERY_KIND_TAG,
            REFUSAL_KIND_TAG
        ]
    );
    let sources: BTreeSet<_> = held
        .read_keys
        .lock()
        .unwrap()
        .iter()
        .filter(|(table, key)| table == "derived-items-g1" && key.starts_with(&digest))
        .map(|(_, key)| key[..super::counting_store::EDITION_SOURCE_KEY_LENGTH].to_vec())
        .collect();
    assert_eq!(
        sources.len(),
        2,
        "both distinct immutable sources must be validated"
    );
    assert_held_items_not_materialized(&held, &materialized, &parts);
    assert_eq!(
        held.journal
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot completed")
            .namespace_state(held.namespace),
        Some(&NamespaceState::Pending {
            cause: PendingCause::RetentionBound {
                limit: RetentionLimit::EntryCount
            }
        }),
        "the confirmed namespace is held again by the bound at once"
    );
    assert!(held.claims > 0);
}

#[test]
fn an_explicit_publication_refused_for_its_own_size_has_read_no_claim_row_of_the_held_namespace() {
    let code = call_then_memory_code();
    let held = held(&code, |_| {});

    let before = (
        held.journal
            .catalog_usage()
            .unwrap()
            .continue_value()
            .expect("usage completed"),
        held.journal.last_sequence().unwrap(),
        held.journal
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("source operation completed")
            .revision(),
    );

    held.read_keys.lock().unwrap().clear();
    held.copied_rows.lock().unwrap().clear();
    let (refused, materialized, parts) =
        precision_journal::item_materialization_probe::capture(|| {
            try_publish(&held.journal, &code, true)
        });

    let Err(JournalError::Derived(DerivedError::Bound(bound))) = refused else {
        panic!(
            "the candidate retains as many entries as the held namespace and exceeds the bound: {refused:?}"
        );
    };
    assert!(
        matches!(
            bound,
            ResourceBoundError::LimitReached {
                bound: ResourceBound::EntryCount,
                ..
            }
        ),
        "{bound:?}"
    );
    assert_held_items_not_materialized(&held, &materialized, &parts);
    assert_eq!(
        (
            held.journal
                .catalog_usage()
                .unwrap()
                .continue_value()
                .expect("usage completed"),
            held.journal.last_sequence().unwrap(),
            held.journal
                .arbitration_snapshot()
                .unwrap()
                .continue_value()
                .expect("source operation completed")
                .revision(),
        ),
        before,
        "a declined candidate leaves no partial row and moves no revision"
    );
}

#[test]
fn publishing_the_content_a_held_namespace_already_holds_changes_nothing_and_reads_no_claim_row() {
    let code = call_then_memory_code();
    let held = held(&code, |_| {});
    let sequence = held.journal.last_sequence().unwrap();

    held.read_keys.lock().unwrap().clear();
    held.copied_rows.lock().unwrap().clear();
    let (outcome, materialized, parts) =
        precision_journal::item_materialization_probe::capture(|| {
            try_publish(&held.journal, &code, false)
        });
    let outcome = outcome.unwrap();

    assert!(
        matches!(outcome, PublicationOutcome::Unchanged { .. }),
        "{outcome:?}"
    );
    assert_eq!(held.journal.last_sequence().unwrap(), sequence);
    assert_held_items_not_materialized(&held, &materialized, &parts);
}
