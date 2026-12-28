//! A second family generation is read and written through its routes: namespaces of every active generation are
//! listed, paged and indexed in one semantic order, and a sealed family is preserved and read by nothing.

use std::collections::BTreeSet;

use precision_binary_model::VirtualAddress;
use precision_claims::{NamespaceId, NativeQualificationRefusal};
use precision_journal::{
    AppendRequest, DerivedError, FamilyGeneration, Journal, JournalError, NamespaceState,
    PendingCause, PublicationOutcome, PublicationResources, StoreLayoutRefusal,
};
use precision_resource_bounds::ResourceBounds;
use precision_store::{Store, StoreRead, StoreWriter, TableName};
use precision_store_redb::RedbStore;

use super::counting_store::{EDITION_SOURCE_KEY_LENGTH, NAMESPACE_DIGEST_LENGTH};
use super::support::{
    call_then_memory_code, call_then_memory_code_with_operand, native_selectors,
    publish_fixture_outcome, publish_native, publish_unselected, select_request, source_element,
};
use crate::common::native_publication::{
    native_fixture, native_fixture_with_minimum_characters, native_fixture_with_returns,
};
use crate::common::{Project, person, status_evidence};

const STATE: &str = "state";

fn generation(number: u64) -> FamilyGeneration {
    FamilyGeneration::new(std::num::NonZeroU64::new(number).unwrap())
}

/// Every role of a family, in the order the tables are compared.
const ROLES: [&str; 6] = [
    "derived-catalog",
    "derived-namespaces",
    "derived-items",
    "derived-owners",
    "derived-elements",
    "derived-attestations",
];

/// The rows of one table, key and value, on the closed store.
fn rows(store: &RedbStore, table: &str) -> Vec<(Vec<u8>, Vec<u8>)> {
    store
        .read()
        .unwrap()
        .scan_from(TableName::new(table).unwrap(), &[], usize::MAX)
        .unwrap()
        .into_iter()
        .map(|row| (row.key().to_vec(), row.value().to_vec()))
        .collect()
}

/// The rows of the six tables of one generation, on the closed store.
fn family_rows(store: &RedbStore, number: u64) -> Vec<Vec<(Vec<u8>, Vec<u8>)>> {
    ROLES
        .iter()
        .map(|role| rows(store, &format!("{role}-g{number}")))
        .collect()
}

/// One logical control and one immutable production with its precisely keyed attestation.
fn assert_single_production(family: &[Vec<(Vec<u8>, Vec<u8>)>], namespace: NamespaceId) {
    let identity = namespace.identity();
    let control_key = identity.digest();
    let [(logical, _), (producing, _)] = family[1].as_slice() else {
        panic!("expected one control and one production for {namespace:?}");
    };
    assert_eq!(logical, control_key);
    assert_eq!(producing.len(), EDITION_SOURCE_KEY_LENGTH);
    assert!(producing.starts_with(control_key));
    let [(attestation, _)] = family[5].as_slice() else {
        panic!("expected one attestation for {namespace:?}");
    };
    assert_eq!(attestation, producing);
}

/// The bytes the catalogue accounting counts in the rows of one family: headers, items and both indexes.
fn counted_bytes(family: &[Vec<(Vec<u8>, Vec<u8>)>]) -> u64 {
    family[1..=4]
        .iter()
        .flatten()
        .map(|(key, value)| u64::try_from(key.len() + value.len()).unwrap())
        .sum()
}

/// The stored value of one state key, on the closed store.
fn state(store: &RedbStore, key: &[u8]) -> Option<Vec<u8>> {
    store
        .read()
        .unwrap()
        .get(TableName::new(STATE).unwrap(), key)
        .unwrap()
}

fn descriptor_key(number: u64) -> Vec<u8> {
    [b"family-descriptor/".as_slice(), &number.to_be_bytes()].concat()
}

/// A sealed descriptor record: the version, the sealed state, the generation, then the bytes the family held.
fn sealed_descriptor(number: u64, bytes: u64) -> Vec<u8> {
    [
        [1, 2].as_slice(),
        &number.to_be_bytes(),
        &bytes.to_be_bytes(),
    ]
    .concat()
}

fn route_key(namespace: NamespaceId) -> Vec<u8> {
    [
        b"namespace-route/".as_slice(),
        namespace.identity().digest().as_slice(),
    ]
    .concat()
}

/// A route record: the version byte, then the generation.
fn route_value(number: u64) -> Vec<u8> {
    [[1].as_slice(), &number.to_be_bytes()].concat()
}

/// The namespaces of every page of the summary listing, with the page size `limit`.
fn listed(journal: &Journal<RedbStore>, limit: usize) -> Vec<NamespaceId> {
    let revision = journal
        .analysis_summary()
        .unwrap()
        .continue_value()
        .expect("summary must complete")
        .revision;
    let mut seen = Vec::new();
    let mut after = None;
    loop {
        let page = journal
            .namespace_summaries_page(Some(revision), after, limit)
            .unwrap()
            .continue_value()
            .expect("summary page must complete");
        let Some(last) = page.items.last() else {
            return seen;
        };
        after = Some(last.namespace);
        seen.extend(page.items.iter().map(|item| item.namespace));
    }
}

/// Three fixture codes that each publish claims and differ only in one operand.
fn codes() -> [Vec<u8>; 3] {
    [0x28, 0x2c, 0x30].map(call_then_memory_code_with_operand)
}

#[test]
fn a_namespace_published_after_an_advance_is_stored_and_routed_in_the_new_generation() {
    let project = Project::new();
    let journal = &project.journal;
    let (first, _) = publish_unselected(journal, &codes()[0]);
    let advance = journal
        .advance_family_generation(
            journal
                .analysis_summary()
                .unwrap()
                .continue_value()
                .expect("summary must complete")
                .revision,
            &[],
        )
        .unwrap()
        .continue_value()
        .expect("generation advance must complete");
    assert_eq!(advance.opened, generation(2));
    assert!(advance.sealed.is_empty() && advance.withdrawn.is_empty());
    let (second, _) = publish_unselected(journal, &codes()[1]);
    let (_, (first_rows, second_rows, route)) = project.read_closed(|store| {
        (
            family_rows(store, 1),
            family_rows(store, 2),
            state(store, &route_key(second)),
        )
    });
    assert_single_production(&first_rows, first);
    assert_single_production(&second_rows, second);
    assert!(!second_rows[2].is_empty() && !second_rows[3].is_empty() && !second_rows[4].is_empty());
    assert_eq!(route, Some(route_value(2)));
}

#[test]
fn every_listing_covers_the_namespaces_of_every_active_generation_in_one_order() {
    let project = Project::new();
    let journal = &project.journal;
    let [first_code, second_code, third_code] = codes();
    let mut published = Vec::new();
    for (index, code) in [first_code, second_code, third_code].iter().enumerate() {
        if index > 0 {
            journal
                .advance_family_generation(
                    journal
                        .analysis_summary()
                        .unwrap()
                        .continue_value()
                        .expect("summary must complete")
                        .revision,
                    &[],
                )
                .unwrap()
                .continue_value()
                .expect("generation advance must complete");
        }
        published.push(publish_unselected(journal, code));
    }
    assert!(
        published.iter().all(|(_, claim_count)| *claim_count > 0),
        "every fixture must publish claims, or the owner comparison is vacuous"
    );
    let expected: BTreeSet<NamespaceId> =
        published.iter().map(|(namespace, _)| *namespace).collect();
    assert_eq!(
        expected.len(),
        3,
        "three distinct namespaces, or the comparison is vacuous"
    );
    let check = |journal: &Journal<RedbStore>| {
        assert_eq!(
            journal
                .analysis_summary()
                .unwrap()
                .continue_value()
                .expect("summary must complete")
                .namespace_count,
            3
        );
        for limit in [1, 2, usize::MAX] {
            let seen = listed(journal, limit);
            assert_eq!(
                seen.iter().copied().collect::<BTreeSet<_>>(),
                expected,
                "every namespace is listed once with pages of {limit}"
            );
            assert_eq!(seen.len(), 3);
            assert!(
                seen.windows(2).all(|pair| pair[0] < pair[1]),
                "pages follow the namespace key order, not the generation order"
            );
        }
        for (namespace, claim_count) in &published {
            let claims = journal
                .namespace_claims_page(*namespace, None, None, usize::MAX)
                .unwrap()
                .continue_value()
                .expect("claim page must complete");
            assert_eq!(claims.items.len(), *claim_count);
            let owners = journal
                .claim_owners_page(claims.items[0].id(), None, None, 10)
                .unwrap()
                .continue_value()
                .expect("owner page must complete");
            assert_eq!(owners.items, vec![*namespace]);
        }
        let snapshot = journal
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot must complete");
        let held: BTreeSet<NamespaceId> = snapshot
            .claim_owners()
            .unwrap()
            .continue_value()
            .expect("owner read must complete")
            .into_values()
            .flatten()
            .collect();
        assert_eq!(held, expected, "the owner index covers every generation");
        let retained: usize = published.iter().map(|(_, count)| count).sum();
        assert_eq!(
            snapshot
                .retained_claims()
                .unwrap()
                .continue_value()
                .expect("claim read must complete")
                .len(),
            retained
        );
    };
    check(journal);
    let reopened = project.reopened();
    check(&reopened.journal);
}

#[test]
fn the_owners_of_one_claim_held_in_two_generations_page_in_namespace_order() {
    let project = Project::new();
    let code = call_then_memory_code();
    let fixtures = [4, 8].map(|minimum| native_fixture_with_minimum_characters(&code, minimum));
    for fixture in &fixtures {
        project
            .journal
            .append(&select_request(&fixture.recipe))
            .unwrap()
            .continue_value()
            .expect("selection must complete");
    }
    let claim = fixtures[0].claims[0].id();
    let mut owners = Vec::new();
    for (index, fixture) in fixtures.into_iter().enumerate() {
        if index > 0 {
            project
                .journal
                .advance_family_generation(
                    project
                        .journal
                        .analysis_summary()
                        .unwrap()
                        .continue_value()
                        .expect("summary must complete")
                        .revision,
                    &[],
                )
                .unwrap()
                .continue_value()
                .expect("generation advance must complete");
        }
        assert!(
            fixture.claims.iter().any(|held| held.id() == claim),
            "both namespaces must hold the claim, or the merge is not exercised"
        );
        owners.push(fixture.recipe.namespace().unwrap());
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
    }
    owners.sort();
    assert_eq!(owners.len(), 2, "two distinct namespaces own the claim");
    let page = |after, limit| {
        project
            .journal
            .claim_owners_page(claim, None, after, limit)
            .unwrap()
            .continue_value()
            .expect("owner page must complete")
            .items
    };
    assert_eq!(
        page(None, 10),
        owners,
        "both generations answer in key order"
    );
    assert_eq!(page(None, 1), vec![owners[0]]);
    assert_eq!(page(Some(owners[0]), 1), vec![owners[1]]);
    assert_eq!(page(Some(owners[1]), 1), Vec::<NamespaceId>::new());
}

#[test]
fn the_element_index_and_the_evidence_pages_resolve_a_namespace_in_a_later_generation() {
    let project = Project::new();
    let journal = &project.journal;
    publish_unselected(journal, &codes()[1]);
    journal
        .advance_family_generation(
            journal
                .analysis_summary()
                .unwrap()
                .continue_value()
                .expect("summary must complete")
                .revision,
            &[],
        )
        .unwrap()
        .continue_value()
        .expect("generation advance must complete");
    let code = codes()[0].clone();
    let (namespace, claim_count) = publish_unselected(journal, &code);
    let fixture = native_fixture(&code);
    let element = source_element(&fixture);
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    assert!(
        claim_count > 0,
        "the fixture must publish claims, or the comparison is vacuous"
    );
    let indexed = snapshot
        .claims_of_element(&element)
        .unwrap()
        .continue_value()
        .expect("claim read must complete");
    assert!(
        !indexed.is_empty() && indexed.len() <= claim_count,
        "the element index of the second generation answers for its namespace"
    );
    let summary = journal
        .namespace_summaries_page(None, None, usize::MAX)
        .unwrap()
        .continue_value()
        .expect("summary page must complete")
        .items
        .into_iter()
        .find(|row| row.namespace == namespace)
        .unwrap();
    let page = journal
        .namespace_rows_page(
            namespace,
            precision_journal::EvidenceKind::Reference,
            None,
            None,
            usize::MAX,
        )
        .unwrap()
        .continue_value()
        .expect("evidence page must complete");
    assert_eq!(
        u64::try_from(page.items.len()).unwrap(),
        summary.reference_rows
    );
    assert!(summary.reference_rows > 0);
}

#[test]
fn sealing_the_selected_family_withdraws_its_routes_preserves_its_rows_and_renews_the_incarnation()
{
    let project = Project::new();
    let journal = &project.journal;
    let (namespace, _) = publish_unselected(journal, &codes()[0]);
    let before = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete")
        .revision();
    let (project, preserved) = project.read_closed(|store| family_rows(store, 1));
    let journal = &project.journal;
    let advance = journal
        .advance_family_generation(
            journal
                .analysis_summary()
                .unwrap()
                .continue_value()
                .expect("summary must complete")
                .revision,
            &[FamilyGeneration::FIRST],
        )
        .unwrap()
        .continue_value()
        .expect("generation advance must complete");
    let sealed_bytes = counted_bytes(&preserved);
    assert!(sealed_bytes > 0);
    assert_eq!(advance.sealed, vec![FamilyGeneration::FIRST]);
    assert_eq!(advance.opened, generation(2));
    assert_eq!(advance.withdrawn, vec![namespace]);
    assert_eq!(
        journal
            .analysis_summary()
            .unwrap()
            .continue_value()
            .expect("summary must complete")
            .namespace_count,
        0
    );
    assert_eq!(listed(journal, 10), Vec::<NamespaceId>::new());
    let absent = journal.namespace_claims_page(namespace, None, None, 1);
    assert!(
        matches!(
            absent,
            Err(JournalError::Derived(DerivedError::MissingNamespace { namespace: held })) if held == namespace
        ),
        "a withdrawn namespace is no longer in the catalogue: {absent:?}"
    );
    let after = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete")
        .revision();
    assert_ne!(
        before, after,
        "the sealed catalogue is a different incarnation"
    );
    let (project, (sealed_rows, route, descriptor, selector)) = project.read_closed(|store| {
        (
            family_rows(store, 1),
            state(store, &route_key(namespace)),
            state(store, &descriptor_key(1)),
            state(store, b"layout-selector"),
        )
    });
    assert_eq!(
        sealed_rows, preserved,
        "a sealed family keeps every row byte for byte"
    );
    assert_eq!(route, None, "the route into the sealed family is withdrawn");
    assert_eq!(
        descriptor,
        Some(sealed_descriptor(1, sealed_bytes)),
        "the descriptor records the sealed state and the bytes the family held"
    );
    assert_eq!(selector, Some(route_value(2)));
    let (again, _, outcome) =
        publish_fixture_outcome(&project.journal, native_fixture(&codes()[0]));
    assert_eq!(again, namespace, "the same output is the same namespace");
    assert!(
        matches!(outcome, PublicationOutcome::Excluded { .. }),
        "{outcome:?}"
    );
    assert_eq!(listed(&project.journal, 10), vec![namespace]);
    let reopened = project.reopened();
    assert_eq!(listed(&reopened.journal, 10), vec![namespace]);
}

#[test]
fn a_sealed_family_keeps_counting_in_the_catalogue_total_and_the_store_reopens() {
    let project = Project::new();
    publish_unselected(&project.journal, &codes()[0]);
    let before = project
        .journal
        .analysis_summary()
        .unwrap()
        .continue_value()
        .expect("summary must complete")
        .cumulative_bytes;
    let (project, family) = project.read_closed(|store| family_rows(store, 1));
    let sealed_bytes = counted_bytes(&family);
    project
        .journal
        .advance_family_generation(
            project
                .journal
                .analysis_summary()
                .unwrap()
                .continue_value()
                .expect("summary must complete")
                .revision,
            &[FamilyGeneration::FIRST],
        )
        .unwrap()
        .continue_value()
        .expect("generation advance must complete");
    let after = project
        .journal
        .analysis_summary()
        .unwrap()
        .continue_value()
        .expect("summary must complete")
        .cumulative_bytes;
    // The route leaves the accounting and the baseline loss record enters it; the sealed rows stay.
    let route = u64::try_from(b"namespace-route/".len() + 32 + 9).unwrap();
    let loss = u64::try_from(b"baseline-unavailable/".len() + 32 + 10).unwrap();
    assert_eq!(
        after,
        before - route + loss,
        "the {sealed_bytes} sealed bytes are protected retention and stay counted"
    );
    let reopened = project.reopened();
    assert_eq!(
        reopened
            .journal
            .analysis_summary()
            .unwrap()
            .continue_value()
            .expect("summary must complete")
            .cumulative_bytes,
        after,
        "the reopened catalogue reconciles the total with the sealed bytes"
    );
    let (again, _) = publish_unselected(&reopened.journal, &codes()[1]);
    assert_eq!(listed(&reopened.journal, 10), vec![again]);
    let reopened = reopened.reopened();
    assert!(
        reopened
            .journal
            .analysis_summary()
            .unwrap()
            .continue_value()
            .expect("summary must complete")
            .cumulative_bytes
            > after,
        "a namespace published after the seal adds to the sealed bytes"
    );
}

#[test]
fn an_advance_the_bounds_do_not_admit_is_refused_and_leaves_the_store_unchanged() {
    let project = Project::new();
    publish_unselected(&project.journal, &codes()[0]);
    let held = project
        .journal
        .analysis_summary()
        .unwrap()
        .continue_value()
        .expect("summary must complete")
        .cumulative_bytes;
    let (project, before) =
        project.read_closed(|store| (family_rows(store, 1), rows(store, STATE)));
    let tight = project.reopened_with_bounds(
        ResourceBounds::builder()
            .derived_cache_size_bytes(held)
            .build(),
    );
    let refused = tight
        .journal
        .advance_family_generation(
            tight
                .journal
                .analysis_summary()
                .unwrap()
                .continue_value()
                .expect("summary must complete")
                .revision,
            &[FamilyGeneration::FIRST],
        )
        .unwrap_err();
    assert!(
        matches!(
            refused,
            JournalError::Derived(DerivedError::CatalogOverLimit(refusal))
                if refusal.figure != precision_journal::CatalogFigure::Namespaces
        ),
        "the baseline loss records the advance writes do not fit the bound: {refused:?}"
    );
    let (_, after) = tight.read_closed(|store| (family_rows(store, 1), rows(store, STATE)));
    assert_eq!(after, before, "the refused advance changed nothing");
}

#[test]
fn a_publication_made_before_a_sealing_advance_is_stale_afterwards() {
    let project = Project::new();
    let journal = &project.journal;
    let fixture = native_fixture(&codes()[0]);
    let capability = journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let reads = fixture
        .certificate(&snapshot, &native_selectors(&fixture.qualification))
        .unwrap();
    journal
        .advance_family_generation(
            journal
                .analysis_summary()
                .unwrap()
                .continue_value()
                .expect("summary must complete")
                .revision,
            &[FamilyGeneration::FIRST],
        )
        .unwrap()
        .continue_value()
        .expect("generation advance must complete");
    let outcome = journal
        .publish_namespace_fixture(
            &capability,
            snapshot.revision(),
            fixture.claims.clone(),
            reads,
            fixture.qualification.clone(),
            &precision_journal::PublicationResources::builder()
                .producer(&fixture.run)
                .build(),
        )
        .unwrap();
    assert!(
        matches!(
            &outcome,
            std::ops::ControlFlow::Continue(PublicationOutcome::Stale { .. })
        ),
        "a publication read under the old incarnation is refused: {outcome:?}"
    );
}

#[test]
fn a_generation_that_cannot_be_sealed_is_refused_and_leaves_the_store_unchanged() {
    let project = Project::new();
    publish_unselected(&project.journal, &codes()[0]);
    let (project, before) =
        project.read_closed(|store| (family_rows(store, 1), rows(store, STATE)));
    let unknown = project
        .journal
        .advance_family_generation(
            project
                .journal
                .analysis_summary()
                .unwrap()
                .continue_value()
                .expect("summary must complete")
                .revision,
            &[generation(7)],
        )
        .unwrap_err();
    assert!(
        matches!(
            unknown,
            JournalError::Derived(DerivedError::UnknownFamily { generation: 7 })
        ),
        "{unknown:?}"
    );
    project
        .journal
        .advance_family_generation(
            project
                .journal
                .analysis_summary()
                .unwrap()
                .continue_value()
                .expect("summary must complete")
                .revision,
            &[FamilyGeneration::FIRST],
        )
        .unwrap()
        .continue_value()
        .expect("generation advance must complete");
    let twice = project
        .journal
        .advance_family_generation(
            project
                .journal
                .analysis_summary()
                .unwrap()
                .continue_value()
                .expect("summary must complete")
                .revision,
            &[FamilyGeneration::FIRST],
        )
        .unwrap_err();
    assert!(
        matches!(
            twice,
            JournalError::Derived(DerivedError::FamilyAlreadySealed { generation: 1 })
        ),
        "{twice:?}"
    );
    let (_, (sealed, _)) = project.read_closed(|store| (family_rows(store, 1), rows(store, STATE)));
    assert_eq!(
        sealed, before.0,
        "the refused advances left the family as it was"
    );
}

/// Writes one state row on the closed store.
fn put_state(directory: &tempfile::TempDir, key: &[u8], value: &[u8]) {
    put_row(directory, STATE, key, value);
}

fn reopen(directory: &tempfile::TempDir) -> Result<Journal<RedbStore>, JournalError> {
    let store = RedbStore::open(&Project::store_path(directory)).unwrap();
    let std::ops::ControlFlow::Continue(journal) =
        crate::common::open_journal(store, directory.path(), ResourceBounds::default())?
    else {
        panic!("journal open stopped");
    };
    Ok(journal)
}

/// Writes one row of one table on the closed store.
fn put_row(directory: &tempfile::TempDir, table: &str, key: &[u8], value: &[u8]) {
    let store = RedbStore::open(&Project::store_path(directory)).unwrap();
    let mut writer = store.write().unwrap();
    writer
        .put(TableName::new(table).unwrap(), key, value)
        .unwrap();
    writer.commit().unwrap();
}

#[test]
fn a_row_no_header_accounts_for_in_a_later_generation_is_refused_by_its_table_count() {
    const OWNER_KEY_LENGTH: usize = NAMESPACE_DIGEST_LENGTH + EDITION_SOURCE_KEY_LENGTH;

    let project = Project::new();
    publish_unselected(&project.journal, &codes()[0]);
    project
        .journal
        .advance_family_generation(
            project
                .journal
                .analysis_summary()
                .unwrap()
                .continue_value()
                .expect("summary must complete")
                .revision,
            &[],
        )
        .unwrap()
        .continue_value()
        .expect("generation advance must complete");
    publish_unselected(&project.journal, &codes()[1]);
    let Project { directory, journal } = project;
    drop(journal);
    put_row(
        &directory,
        "derived-owners-g2",
        &[0xab; OWNER_KEY_LENGTH],
        b"",
    );
    let before = crate::common::stored_rows(&directory);
    let refused = reopen(&directory).unwrap_err();
    assert!(
        matches!(
            &refused,
            JournalError::Derived(DerivedError::IndexRowCountMismatch { table, .. })
                if table == "derived-owners-g2"
        ),
        "the exhaustive count covers every active generation: {refused:?}"
    );
    assert_eq!(crate::common::stored_rows(&directory), before);
}

#[test]
fn a_header_no_route_names_in_a_later_generation_is_refused() {
    let project = Project::new();
    publish_unselected(&project.journal, &codes()[0]);
    project
        .journal
        .advance_family_generation(
            project
                .journal
                .analysis_summary()
                .unwrap()
                .continue_value()
                .expect("summary must complete")
                .revision,
            &[],
        )
        .unwrap()
        .continue_value()
        .expect("generation advance must complete");
    let (namespace, _) = publish_unselected(&project.journal, &codes()[1]);
    let Project { directory, journal } = project;
    drop(journal);
    let store = RedbStore::open(&Project::store_path(&directory)).unwrap();
    let mut writer = store.write().unwrap();
    writer
        .delete(TableName::new(STATE).unwrap(), &route_key(namespace))
        .unwrap();
    writer.commit().unwrap();
    drop(store);
    let refused = reopen(&directory).unwrap_err();
    assert!(
        matches!(
            refused,
            JournalError::StoreLayoutRefused {
                refusal: StoreLayoutRefusal::NamespaceWithoutRoute { count: 1 },
                ..
            }
        ),
        "{refused:?}"
    );
}

#[test]
fn a_selector_naming_a_sealed_family_is_refused_with_the_store_unchanged() {
    let project = Project::new();
    project
        .journal
        .advance_family_generation(
            project
                .journal
                .analysis_summary()
                .unwrap()
                .continue_value()
                .expect("summary must complete")
                .revision,
            &[],
        )
        .unwrap()
        .continue_value()
        .expect("generation advance must complete");
    let Project { directory, journal } = project;
    drop(journal);
    put_state(&directory, &descriptor_key(2), &sealed_descriptor(2, 0));
    let refused = reopen(&directory).unwrap_err();
    assert!(
        matches!(
            refused,
            JournalError::StoreLayoutRefused {
                refusal: StoreLayoutRefusal::SelectedFamilySealed { generation: 2 },
                ..
            }
        ),
        "{refused:?}"
    );
}

#[test]
fn a_route_into_a_sealed_family_is_refused_with_the_store_unchanged() {
    let project = Project::new();
    publish_unselected(&project.journal, &codes()[0]);
    project
        .journal
        .advance_family_generation(
            project
                .journal
                .analysis_summary()
                .unwrap()
                .continue_value()
                .expect("summary must complete")
                .revision,
            &[],
        )
        .unwrap()
        .continue_value()
        .expect("generation advance must complete");
    let Project { directory, journal } = project;
    drop(journal);
    put_state(&directory, &descriptor_key(1), &sealed_descriptor(1, 0));
    let refused = reopen(&directory).unwrap_err();
    assert!(
        matches!(
            refused,
            JournalError::StoreLayoutRefused {
                refusal: StoreLayoutRefusal::RouteWithoutHeader { count: 1 },
                ..
            }
        ),
        "{refused:?}"
    );
}

/// Publishes the native fixture of `code` with one unproven-root refusal added when `drifted` is set.
fn publish_with_drift(journal: &Journal<RedbStore>, code: &[u8], drifted: bool) -> NamespaceId {
    let mut fixture = native_fixture_with_returns(code, &BTreeSet::new());
    if drifted {
        fixture
            .qualification
            .refusals
            .push(NativeQualificationRefusal::UnprovenRoot {
                address: VirtualAddress::new(precision_fixtures::SMALL_IMAGE_TEXT_ADDRESS + 0x20),
            });
    }
    let namespace = fixture.recipe.namespace().unwrap();
    let capability = journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let reads = fixture
        .certificate(&snapshot, &native_selectors(&fixture.qualification))
        .unwrap();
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
        .expect("publication must complete");
    namespace
}

#[test]
fn every_header_write_of_a_namespace_in_a_later_generation_goes_through_its_route() {
    let project = Project::new();
    let (first_namespace, _) = publish_unselected(&project.journal, &codes()[1]);
    let (project, original_first) = project.read_closed(|store| family_rows(store, 1));
    let journal = &project.journal;
    journal
        .advance_family_generation(
            journal
                .analysis_summary()
                .unwrap()
                .continue_value()
                .expect("summary must complete")
                .revision,
            &[],
        )
        .unwrap()
        .continue_value()
        .expect("generation advance must complete");
    let code = codes()[0].clone();
    let namespace = publish_with_drift(journal, &code, false);
    let recipe = native_fixture_with_returns(&code, &BTreeSet::new()).recipe;
    journal
        .append(&select_request(&recipe))
        .unwrap()
        .continue_value()
        .expect("selection must complete");
    assert_eq!(publish_with_drift(journal, &code, true), namespace);
    let namespace_state = |journal: &Journal<RedbStore>| {
        status_evidence(journal)
            .namespaces
            .remove(&namespace)
            .unwrap()
            .state
    };
    assert!(
        matches!(
            namespace_state(journal),
            NamespaceState::Pending {
                cause: PendingCause::Drift { .. }
            }
        ),
        "a changed output of a namespace in the second generation is pending drift"
    );
    let confirmation = AppendRequest::builder()
        .attribution(person())
        .edits(Vec::new())
        .drift_confirmations(vec![namespace])
        .build();
    journal
        .append(&confirmation)
        .unwrap()
        .continue_value()
        .expect("confirmation must complete");
    assert_eq!(namespace_state(journal), NamespaceState::Current);
    let (_owner, context) = crate::common::native_publication::standalone_context(journal.bounds());
    journal
        .require_selected_reconstruction(
            &BTreeSet::new(),
            journal
                .selection_headers()
                .unwrap()
                .continue_value()
                .expect("selection headers must complete")
                .revision,
            &context,
        )
        .unwrap()
        .continue_value()
        .expect("reconstruction publication must complete");
    assert_eq!(
        namespace_state(journal),
        NamespaceState::Pending {
            cause: PendingCause::ReconstructionRequired
        },
        "the reconstruction flip rewrites the header in the family its route names"
    );
    let (_, (first_family, second_family, route)) = project.read_closed(|store| {
        (
            family_rows(store, 1),
            family_rows(store, 2),
            state(store, &route_key(namespace)),
        )
    });
    assert_single_production(&first_family, first_namespace);
    assert_single_production(&second_family, namespace);
    assert_eq!(first_family[1..], original_first[1..]);
    assert_eq!(route, Some(route_value(2)));
}

#[test]
fn a_validation_made_at_another_revision_is_not_trusted_by_the_writer() {
    let project = Project::new();
    let journal = &project.journal;
    let code = codes()[0].clone();
    let namespace = publish_with_drift(journal, &code, false);
    let recipe = native_fixture_with_returns(&code, &BTreeSet::new()).recipe;
    journal
        .append(&select_request(&recipe))
        .unwrap()
        .continue_value()
        .expect("selection must complete");
    let state = |journal: &Journal<RedbStore>| {
        status_evidence(journal)
            .namespaces
            .remove(&namespace)
            .unwrap()
            .state
    };
    assert_eq!(state(journal), NamespaceState::Current);
    let validated = BTreeSet::from([namespace]);
    let validated_at = journal
        .selection_headers()
        .unwrap()
        .continue_value()
        .expect("selection headers must complete")
        .revision;
    let (_owner, context) = crate::common::native_publication::standalone_context(journal.bounds());

    let kept = journal
        .require_selected_reconstruction(&validated, validated_at, &context)
        .unwrap();

    assert!(
        matches!(
            &kept,
            std::ops::ControlFlow::Continue(PublicationOutcome::Unchanged { .. })
        ),
        "{kept:?}"
    );
    assert_eq!(
        state(journal),
        NamespaceState::Current,
        "a validation read at the store's own revision is trusted"
    );

    journal
        .append(&crate::common::assert_request(&[
            crate::common::name_claim(
                0x1000,
                "later",
                precision_claims::SourceClass::HumanDecision,
            ),
        ]))
        .unwrap()
        .continue_value()
        .expect("append must complete");
    let flipped = journal
        .require_selected_reconstruction(&validated, validated_at, &context)
        .unwrap();

    assert!(
        matches!(
            &flipped,
            std::ops::ControlFlow::Continue(PublicationOutcome::Stored { .. })
        ),
        "{flipped:?}"
    );
    assert_eq!(
        state(journal),
        NamespaceState::Pending {
            cause: PendingCause::ReconstructionRequired
        },
        "the store moved after the validation, so the writer trusts none of it"
    );
}
