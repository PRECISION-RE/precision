//! A family whose rows or root are structurally unreadable is sealed at open: the damage names no namespace, so the
//! family is the unit that can be blamed. Every other refusal stays a refusal.

use precision_binary_model::InputIdentity;
use precision_claims::{NamespaceId, Producer, ProducerName, ProducerVersion};
use precision_journal::{
    CacheConfiguration, CacheWriteOutcome, DerivedError, EvidenceKind, FamilyFault,
    FamilyFaultSite, FamilyGeneration, Journal, JournalError, NamespaceState, PendingCause,
};
use precision_resource_bounds::ResourceBounds;
use precision_store::{Store, StoreRead, StoreWriter, TableName};
use precision_store_redb::RedbStore;

use super::counting_store::{EDITION_SOURCE_KEY_LENGTH, NAMESPACE_DIGEST_LENGTH};
use super::support::{
    call_then_memory_code_with_operand, damage_production_measure, extra_element_key,
    only_production_key, publish_fixture_outcome, publish_unselected,
};
use crate::common::native_publication::native_fixture;
use crate::common::{Project, status_evidence};

const STATE: &str = "state";

fn generation(number: u64) -> FamilyGeneration {
    FamilyGeneration::new(std::num::NonZeroU64::new(number).unwrap())
}

/// The fixture code that publishes the namespace of operand `operand`.
fn code(operand: u8) -> Vec<u8> {
    call_then_memory_code_with_operand(operand)
}

/// Republishes an inspectable candidate whose missing baseline prevents current support.
fn republish_without_baseline(journal: &Journal<RedbStore>, bytes: &[u8]) -> NamespaceId {
    let (namespace, _, outcome) = publish_fixture_outcome(journal, native_fixture(bytes));
    assert!(
        matches!(
            outcome,
            precision_journal::PublicationOutcome::Excluded { .. }
        ),
        "{outcome:?}"
    );
    let summary = status_evidence(journal)
        .namespaces
        .remove(&namespace)
        .unwrap();
    let NamespaceState::Pending {
        cause: PendingCause::BaselineUnavailable { candidate, .. },
    } = summary.state
    else {
        panic!("the retained candidate must require baseline confirmation: {summary:?}");
    };
    assert_eq!(candidate, summary.content_digest);
    namespace
}

fn store(directory: &tempfile::TempDir) -> RedbStore {
    RedbStore::open(&Project::store_path(directory)).unwrap()
}

fn open_with(
    directory: &tempfile::TempDir,
    bounds: ResourceBounds,
) -> Result<Journal<RedbStore>, JournalError> {
    let std::ops::ControlFlow::Continue(journal) =
        crate::common::open_journal(store(directory), directory.path(), bounds)?
    else {
        panic!("journal open stopped");
    };
    Ok(journal)
}

fn open(directory: &tempfile::TempDir) -> Result<Journal<RedbStore>, JournalError> {
    open_with(directory, ResourceBounds::default())
}

/// The rows of one table on the closed store.
fn rows(directory: &tempfile::TempDir, table: &str) -> Vec<(Vec<u8>, Vec<u8>)> {
    store(directory)
        .read()
        .unwrap()
        .scan_from(TableName::new(table).unwrap(), &[], usize::MAX)
        .unwrap()
        .into_iter()
        .map(|row| (row.key().to_vec(), row.value().to_vec()))
        .collect()
}

/// The rows of the six tables of one generation on the closed store.
fn family(directory: &tempfile::TempDir, number: u64) -> Vec<Vec<(Vec<u8>, Vec<u8>)>> {
    [
        "derived-catalog",
        "derived-namespaces",
        "derived-items",
        "derived-owners",
        "derived-elements",
        "derived-attestations",
    ]
    .iter()
    .map(|role| rows(directory, &format!("{role}-g{number}")))
    .collect()
}

fn put(directory: &tempfile::TempDir, table: &str, key: &[u8], value: &[u8]) {
    let store = store(directory);
    let mut writer = store.write().unwrap();
    writer
        .put(TableName::new(table).unwrap(), key, value)
        .unwrap();
    writer.commit().unwrap();
}

fn delete(directory: &tempfile::TempDir, table: &str, key: &[u8]) {
    let store = store(directory);
    let mut writer = store.write().unwrap();
    writer.delete(TableName::new(table).unwrap(), key).unwrap();
    writer.commit().unwrap();
}

/// A project that published one namespace of `operand` in the first family, closed.
fn published(operand: u8) -> (tempfile::TempDir, NamespaceId) {
    let project = Project::new();
    let (namespace, _) = publish_unselected(&project.journal, &code(operand));
    let Project { directory, journal } = project;
    drop(journal);
    (directory, namespace)
}

/// The faults a key no grammar of its table spells leaves, with the table that holds it.
fn unspelled_rows() -> Vec<(&'static str, Vec<u8>, FamilyFaultSite)> {
    let mut unknown_kind = vec![0x11; 32];
    unknown_kind.push(9);
    unknown_kind.extend_from_slice(&[0; 8]);
    vec![
        (
            "derived-namespaces-g1",
            b"short".to_vec(),
            FamilyFaultSite::HeaderKey,
        ),
        ("derived-items-g1", unknown_kind, FamilyFaultSite::ItemKey),
        (
            "derived-owners-g1",
            vec![0x22; 63],
            FamilyFaultSite::OwnerKey,
        ),
        (
            "derived-elements-g1",
            [&[0, 0, 0, 200][..], &[0x33; 70]].concat(),
            FamilyFaultSite::ElementKey,
        ),
        (
            "derived-attestations-g1",
            b"short".to_vec(),
            FamilyFaultSite::AttestationKey,
        ),
    ]
}

#[test]
fn a_row_no_key_grammar_spells_seals_its_family_and_the_store_opens() {
    for (table, key, site) in unspelled_rows() {
        let (directory, namespace) = published(0x28);
        put(&directory, table, &key, b"damaged");
        let preserved = family(&directory, 1);
        let state_before = rows(&directory, STATE);
        assert!(
            state_before
                .iter()
                .any(|(state_key, _)| state_key.starts_with(b"namespace-route/")),
            "the namespace is routed into the damaged family"
        );

        let journal = open(&directory).unwrap_or_else(|error| panic!("{site:?}: {error:?}"));

        let isolations = journal.family_isolations();
        assert_eq!(isolations.len(), 1, "{site:?}");
        assert_eq!(
            isolations[0].faults,
            vec![FamilyFault {
                generation: generation(1),
                site,
                rows: 1,
            }]
        );
        assert_eq!(isolations[0].advance.sealed, vec![generation(1)]);
        assert_eq!(isolations[0].advance.opened, generation(2));
        assert_eq!(isolations[0].advance.withdrawn, vec![namespace]);
        assert_eq!(
            journal
                .analysis_summary()
                .unwrap()
                .continue_value()
                .expect("summary must complete")
                .namespace_count,
            0
        );
        drop(journal);
        assert_eq!(
            family(&directory, 1),
            preserved,
            "{site:?}: the sealed family keeps every row, the damaged one included, byte for byte"
        );

        let state_sealed = rows(&directory, STATE);
        let reopened = open(&directory).unwrap();
        assert_eq!(
            reopened.family_isolations().len(),
            0,
            "{site:?}: a sealed family is not sealed again"
        );
        drop(reopened);
        assert_eq!(
            rows(&directory, STATE),
            state_sealed,
            "{site:?}: the second open changed nothing"
        );
    }
}

#[test]
fn a_report_keyed_before_the_selected_family_was_sealed_is_stale_afterwards() {
    let key_of = |journal: &Journal<RedbStore>| {
        journal
            .cache_key(
                crate::common::input(),
                &Producer::builder()
                    .name(ProducerName::new("derived-analysis").unwrap())
                    .version(ProducerVersion::new("1.0.0").unwrap())
                    .build(),
                CacheConfiguration::of(b"configuration"),
                InputIdentity::of_content(b"witness"),
            )
            .unwrap()
            .continue_value()
            .expect("cache key projection must complete")
    };
    let project = Project::new();
    publish_unselected(&project.journal, &code(0x28));
    let old = key_of(&project.journal);
    let Project { directory, journal } = project;
    drop(journal);
    put(&directory, "derived-namespaces-g1", b"short", b"damaged");

    let journal = open(&directory).unwrap();

    let outcome = journal.cache_result(&old, b"report").unwrap();
    assert!(
        matches!(
            outcome,
            std::ops::ControlFlow::Continue(CacheWriteOutcome::StaleIncarnation { .. })
        ),
        "a write made under the incarnation of the sealed catalogue is refused: {outcome:?}"
    );
    assert_eq!(
        journal.cache_result(&key_of(&journal), b"report").unwrap(),
        std::ops::ControlFlow::Continue(CacheWriteOutcome::Stored)
    );
}

#[test]
fn the_namespaces_of_a_sealed_family_lose_their_baselines() {
    let (directory, namespace) = published(0x28);
    put(&directory, "derived-namespaces-g1", b"short", b"damaged");
    let project = Project {
        journal: open(&directory).unwrap(),
        directory,
    };

    let again = republish_without_baseline(&project.journal, &code(0x28));

    assert_eq!(again, namespace);
    assert!(
        matches!(
            status_evidence(&project.journal).namespaces[&namespace].state,
            NamespaceState::Pending {
                cause: PendingCause::BaselineUnavailable { .. }
            }
        ),
        "the republished output waits for a human confirmation"
    );
}

#[test]
fn a_selected_root_that_does_not_read_seals_its_family() {
    for root in [Some(b"not a root".to_vec()), None] {
        let (directory, namespace) = published(0x28);
        match &root {
            Some(garbage) => put(&directory, "derived-catalog-g1", b"current", garbage),
            None => delete(&directory, "derived-catalog-g1", b"current"),
        }
        let journal = open(&directory).unwrap_or_else(|error| panic!("{root:?}: {error:?}"));

        let isolations = journal.family_isolations();
        assert_eq!(
            isolations[0].faults,
            vec![FamilyFault {
                generation: generation(1),
                site: FamilyFaultSite::Root,
                rows: 1,
            }]
        );
        assert_eq!(isolations[0].advance.withdrawn, vec![namespace]);
        match &root {
            Some(_) => {
                let cause = &*isolations[0].cause;
                assert!(matches!(
                    cause,
                    JournalError::Derived(DerivedError::StoredSource(_))
                ));
                let source = std::error::Error::source(cause)
                    .unwrap()
                    .source()
                    .unwrap()
                    .source()
                    .unwrap()
                    .downcast_ref::<precision_project_format::SourceError<
                        std::convert::Infallible,
                        std::convert::Infallible,
                    >>()
                    .unwrap();
                let precision_project_format::SourceError::Lexical {
                    offset,
                    source: lexical,
                } = source
                else {
                    panic!("the invalid null literal keeps its lexical cause: {source:?}");
                };
                assert_eq!(*offset, 1);
                assert_eq!(lexical.offset(), 1);
                assert_eq!(lexical.kind(), &justjson::ErrorKind::Unexpected(b'o'));
                assert!(std::ptr::eq(
                    std::error::Error::source(source)
                        .unwrap()
                        .downcast_ref::<justjson::Error>()
                        .unwrap(),
                    lexical,
                ));
            }
            None => assert!(matches!(
                &*isolations[0].cause,
                JournalError::Derived(DerivedError::MissingCatalog)
            )),
        }
        drop(journal);
        assert!(
            open(&directory).is_ok(),
            "the successor root is counted from the rows, so the next open reconciles it"
        );
    }
}

#[test]
fn a_healthy_family_outlives_the_damaged_selected_one() {
    let project = Project::new();
    let (kept, _) = publish_unselected(&project.journal, &code(0x28));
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
    let (lost, _) = publish_unselected(&project.journal, &code(0x2c));
    let Project { directory, journal } = project;
    drop(journal);
    put(&directory, "derived-catalog-g2", b"current", b"not a root");

    let journal = open(&directory).unwrap();

    let isolations = journal.family_isolations();
    assert_eq!(isolations[0].advance.sealed, vec![generation(2)]);
    assert_eq!(isolations[0].advance.opened, generation(3));
    assert_eq!(isolations[0].advance.withdrawn, vec![lost]);
    assert_eq!(
        journal
            .analysis_summary()
            .unwrap()
            .continue_value()
            .expect("summary must complete")
            .namespace_count,
        1
    );
    assert!(
        status_evidence(&journal).namespaces.contains_key(&kept),
        "the namespace of the healthy family is still in the catalogue"
    );
    drop(journal);
    let reopened = open(&directory).unwrap();
    assert_eq!(reopened.family_isolations().len(), 0);
    assert_eq!(
        reopened
            .analysis_summary()
            .unwrap()
            .continue_value()
            .expect("summary must complete")
            .namespace_count,
        1
    );
}

#[test]
fn every_damaged_family_is_sealed_by_one_transition() {
    let project = Project::new();
    let (first, _) = publish_unselected(&project.journal, &code(0x28));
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
    let (second, _) = publish_unselected(&project.journal, &code(0x2c));
    let Project { directory, journal } = project;
    drop(journal);
    put(&directory, "derived-namespaces-g1", b"short", b"damaged");
    put(&directory, "derived-owners-g2", &[0x44; 63], b"damaged");

    let journal = open(&directory).unwrap();

    let isolations = journal.family_isolations();
    assert_eq!(isolations.len(), 1, "one open makes one transition");
    assert_eq!(
        isolations[0].advance.sealed,
        vec![generation(1), generation(2)]
    );
    assert_eq!(isolations[0].advance.opened, generation(3));
    let mut withdrawn = isolations[0].advance.withdrawn.clone();
    withdrawn.sort();
    let mut expected = vec![first, second];
    expected.sort();
    assert_eq!(withdrawn, expected);
    assert_eq!(isolations[0].faults.len(), 2);
    assert_eq!(
        journal
            .analysis_summary()
            .unwrap()
            .continue_value()
            .expect("summary must complete")
            .namespace_count,
        0
    );
}

/// The damages that name one namespace: its header, its item rows, and the index rows that carry its digest.
#[derive(Debug, Clone, Copy)]
enum Damage {
    HeaderValue,
    ItemValue,
    MissingOwnerRow,
    ExtraOwnerRow,
    ExtraElementRow,
}

const ATTRIBUTABLE: [Damage; 5] = [
    Damage::HeaderValue,
    Damage::ItemValue,
    Damage::MissingOwnerRow,
    Damage::ExtraOwnerRow,
    Damage::ExtraElementRow,
];

/// Applies `damage` to the rows of `namespace` in the first family, on the closed store.
fn damage_namespace(directory: &tempfile::TempDir, namespace: NamespaceId, damage: Damage) {
    let identity = namespace.identity();
    let key = identity.digest();
    let source = only_production_key(&store(directory).read().unwrap(), key);
    match damage {
        Damage::HeaderValue => {
            damage_production_measure(&store(directory), "derived-namespaces-g1", key);
        }
        Damage::ItemValue => {
            let (item, value) = rows(directory, "derived-items-g1")
                .into_iter()
                .find(|(item, _)| item.starts_with(&source))
                .unwrap();
            put(
                directory,
                "derived-items-g1",
                &item,
                &[value, vec![b' ']].concat(),
            );
        }
        Damage::MissingOwnerRow => {
            let (owner, _) = rows(directory, "derived-owners-g1")
                .into_iter()
                .find(|(owner, _)| owner.get(NAMESPACE_DIGEST_LENGTH..) == Some(source.as_slice()))
                .unwrap();
            delete(directory, "derived-owners-g1", &owner);
        }
        Damage::ExtraOwnerRow => put(
            directory,
            "derived-owners-g1",
            &[&[0xab; NAMESPACE_DIGEST_LENGTH][..], &source].concat(),
            b"",
        ),
        Damage::ExtraElementRow => put(
            directory,
            "derived-elements-g1",
            &extra_element_key(&source),
            b"",
        ),
    }
}

/// A project that published two namespaces in the first family, closed.
fn two_published() -> (tempfile::TempDir, NamespaceId, NamespaceId) {
    let project = Project::new();
    let (damaged, _) = publish_unselected(&project.journal, &code(0x28));
    let (sound, _) = publish_unselected(&project.journal, &code(0x2c));
    let Project { directory, journal } = project;
    drop(journal);
    (directory, damaged, sound)
}

#[test]
fn a_damaged_namespace_is_fenced_alone_and_its_family_keeps_serving_the_others() {
    for damage in ATTRIBUTABLE {
        let (directory, damaged, sound) = two_published();
        damage_namespace(&directory, damaged, damage);
        let preserved = family(&directory, 1);

        let journal = open(&directory).unwrap_or_else(|error| panic!("{damage:?}: {error:?}"));

        let isolations = journal.family_isolations();
        assert_eq!(isolations.len(), 1, "{damage:?}");
        assert_eq!(isolations[0].faults, Vec::new(), "{damage:?}");
        assert_eq!(isolations[0].fenced.len(), 1, "{damage:?}");
        assert_eq!(isolations[0].fenced[0].namespace, damaged);
        assert_eq!(isolations[0].fenced[0].generation, generation(1));
        assert_eq!(isolations[0].advance.sealed, Vec::new(), "{damage:?}");
        assert_eq!(isolations[0].advance.opened, generation(2));
        assert_eq!(isolations[0].advance.withdrawn, vec![damaged]);
        let namespaces = status_evidence(&journal).namespaces;
        assert!(
            namespaces.contains_key(&sound) && !namespaces.contains_key(&damaged),
            "{damage:?}: the sound namespace is served, the damaged one is not"
        );
        drop(journal);
        assert_eq!(
            family(&directory, 1),
            preserved,
            "{damage:?}: the fenced rows stay in their family byte for byte"
        );

        let state_fenced = rows(&directory, STATE);
        let reopened = open(&directory).unwrap();
        assert_eq!(reopened.family_isolations().len(), 0, "{damage:?}");
        assert_eq!(status_evidence(&reopened).namespaces.len(), 1);
        drop(reopened);
        assert_eq!(
            rows(&directory, STATE),
            state_fenced,
            "{damage:?}: the second open changed nothing"
        );
    }
}

#[test]
fn a_rejected_claim_object_does_not_interrupt_an_independent_selection() {
    use super::support::{publish_fixture, select_request};
    use crate::common::{assert_request, name_claim};
    use precision_claims::SourceClass;

    let project = Project::new();
    let fixture = native_fixture(&code(0x2c));
    project
        .journal
        .append(&select_request(&fixture.recipe))
        .unwrap()
        .continue_value()
        .expect("selection completed");
    let (sound, count) = publish_fixture(&project.journal, fixture);
    let (damaged, _) = publish_unselected(&project.journal, &code(0x28));
    let before = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    let expected = before.resolution();
    assert_ne!(expected.facts(), []);
    assert_eq!(before.borrowed_current_claims().len(), count);
    let sound_page = project
        .journal
        .namespace_claims_page(sound, None, None, count)
        .unwrap()
        .continue_value()
        .expect("healthy page completed");
    assert_eq!(sound_page.items.len(), count);
    drop(before);
    let Project { directory, journal } = project;
    drop(journal);

    let (key, _) = rows(&directory, "derived-items-g1")
        .into_iter()
        .find(|(key, _)| {
            key.starts_with(damaged.identity_ref().digest())
                && key.get(EDITION_SOURCE_KEY_LENGTH)
                    == Some(&super::counting_store::CLAIM_KIND_TAG)
        })
        .unwrap();
    put(&directory, "derived-items-g1", &key, br#"{"other":1}"#);
    let preserved = family(&directory, 1);
    let journal = open(&directory).unwrap();
    let reports = journal.family_isolations();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].advance.withdrawn, vec![damaged]);
    assert_eq!(reports[0].advance.sealed, Vec::new());
    let after = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot after isolation completed");
    assert_eq!(after.resolution(), expected);
    let retained = after
        .retained_claims()
        .unwrap()
        .continue_value()
        .expect("retained claims completed");
    assert_eq!(retained.len(), count);
    for claim in &sound_page.items {
        assert!(retained.contains(claim));
    }
    drop(after);
    let healthy = journal
        .namespace_claims_page(sound, None, None, count)
        .unwrap()
        .continue_value()
        .expect("healthy page after isolation completed");
    assert_eq!(healthy.items, sound_page.items);
    assert!(matches!(
        journal.namespace_claims_page(damaged, None, None, 1),
        Err(JournalError::Derived(DerivedError::MissingNamespace { namespace })) if namespace == damaged
    ));
    let note = name_claim(0x1000, "independent name", SourceClass::DebugInformation);
    journal
        .append(&assert_request(std::slice::from_ref(&note)))
        .unwrap()
        .continue_value()
        .expect("unrelated canonical write completed");
    drop(journal);
    assert_eq!(family(&directory, 1), preserved);
    let reopened = open(&directory).unwrap();
    assert_eq!(reopened.family_isolations().len(), 0);
    let current = reopened
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot after append completed");
    assert!(current.borrowed_current_claims().contains(&note));
    for claim in &sound_page.items {
        assert!(current.borrowed_current_claims().contains(claim));
    }
}

#[test]
fn a_fenced_namespace_is_published_again_in_a_later_family_beside_its_fenced_rows() {
    for damage in ATTRIBUTABLE {
        let (directory, damaged, sound) = two_published();
        damage_namespace(&directory, damaged, damage);
        let preserved = family(&directory, 1);
        let project = Project {
            journal: open(&directory).unwrap(),
            directory,
        };

        let again = republish_without_baseline(&project.journal, &code(0x28));

        assert_eq!(again, damaged);
        let evidence = status_evidence(&project.journal);
        assert!(
            matches!(
                evidence.namespaces[&damaged].state,
                NamespaceState::Pending {
                    cause: PendingCause::BaselineUnavailable { .. }
                }
            ),
            "{damage:?}: the republished output waits for a human confirmation"
        );
        assert!(evidence.namespaces.contains_key(&sound));
        let reopened = project.reopened();
        assert_eq!(status_evidence(&reopened.journal).namespaces.len(), 2);
        assert_eq!(reopened.journal.family_isolations().len(), 0);
        let Project { directory, journal } = reopened;
        drop(journal);
        assert_eq!(
            family(&directory, 1),
            preserved,
            "{damage:?}: publishing again never overwrote the fenced rows"
        );
        assert!(
            rows(&directory, "derived-namespaces-g2")
                .iter()
                .any(|(key, _)| key == damaged.identity().digest()),
            "{damage:?}: the namespace was allocated in the next family"
        );
    }
}

#[test]
fn a_page_token_of_fenced_rows_is_stale_once_the_same_output_is_published_again() {
    let project = Project::new();
    let (namespace, _) = publish_unselected(&project.journal, &code(0x28));
    let claims = project
        .journal
        .namespace_claims_page(namespace, None, None, 1)
        .unwrap()
        .continue_value()
        .expect("claim page must complete");
    let rows = project
        .journal
        .namespace_rows_page(namespace, EvidenceKind::Reference, None, None, 1)
        .unwrap()
        .continue_value()
        .expect("evidence page must complete");
    let Project { directory, journal } = project;
    drop(journal);
    damage_namespace(&directory, namespace, Damage::HeaderValue);
    let project = Project {
        journal: open(&directory).unwrap(),
        directory,
    };
    let again = republish_without_baseline(&project.journal, &code(0x28));
    assert_eq!(again, namespace);

    let claims_refused = project
        .journal
        .namespace_claims_page(namespace, Some(claims.binding), None, 1)
        .unwrap_err();
    let rows_refused = project
        .journal
        .namespace_rows_page(
            namespace,
            EvidenceKind::Reference,
            Some(rows.binding),
            None,
            1,
        )
        .unwrap_err();

    for refused in [claims_refused, rows_refused] {
        assert!(
            matches!(refused, JournalError::Derived(DerivedError::StaleCursor)),
            "identical output in a later family is not the content the token was issued for: {refused:?}"
        );
    }
    let fresh = project
        .journal
        .namespace_claims_page(namespace, None, None, 1)
        .unwrap()
        .continue_value()
        .expect("claim page must complete");
    assert_ne!(fresh.binding, claims.binding);
}

#[test]
fn the_index_readers_skip_the_rows_of_a_fenced_namespace() {
    let project = Project::new();
    let (damaged, _) = publish_unselected(&project.journal, &code(0x28));
    let (sound, _) = publish_unselected(&project.journal, &code(0x2c));
    let claim_of = |journal: &Journal<RedbStore>, namespace| {
        journal
            .namespace_claims_page(namespace, None, None, 10)
            .unwrap()
            .continue_value()
            .expect("claim page must complete")
            .items[0]
            .id()
    };
    let damaged_claim = claim_of(&project.journal, damaged);
    let sound_claim = claim_of(&project.journal, sound);
    let Project { directory, journal } = project;
    drop(journal);
    damage_namespace(&directory, damaged, Damage::HeaderValue);

    let journal = open(&directory).unwrap();

    let owners = |claim| {
        journal
            .claim_owners_page(claim, None, None, 10)
            .unwrap()
            .continue_value()
            .expect("owner page must complete")
            .items
    };
    assert_eq!(owners(damaged_claim), Vec::new());
    assert_eq!(owners(sound_claim), vec![sound]);
    let held = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete")
        .claim_owners()
        .unwrap()
        .continue_value()
        .expect("owner read must complete");
    assert!(!held.contains_key(&damaged_claim));
    assert_eq!(
        held[&sound_claim].iter().copied().collect::<Vec<_>>(),
        vec![sound]
    );
}

#[test]
fn every_damaged_namespace_is_fenced_by_one_transition() {
    let (directory, first, second) = two_published();
    damage_namespace(&directory, first, Damage::HeaderValue);
    damage_namespace(&directory, second, Damage::ItemValue);

    let journal = open(&directory).unwrap();

    let isolations = journal.family_isolations();
    assert_eq!(isolations.len(), 1, "one open makes one transition");
    let mut fenced: Vec<_> = isolations[0].fenced.iter().map(|f| f.namespace).collect();
    fenced.sort();
    let mut expected = vec![first, second];
    expected.sort();
    assert_eq!(fenced, expected);
    assert_eq!(
        journal
            .analysis_summary()
            .unwrap()
            .continue_value()
            .expect("summary must complete")
            .namespace_count,
        0
    );
}

#[test]
fn a_family_fault_and_a_damaged_namespace_elsewhere_make_one_transition() {
    let project = Project::new();
    publish_unselected(&project.journal, &code(0x28));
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
    let (damaged, _) = publish_unselected(&project.journal, &code(0x2c));
    let Project { directory, journal } = project;
    drop(journal);
    put(&directory, "derived-owners-g1", &[0x44; 63], b"damaged");
    damage_production_measure(
        &store(&directory),
        "derived-namespaces-g2",
        damaged.identity().digest(),
    );

    let journal = open(&directory).unwrap();

    let isolations = journal.family_isolations();
    assert_eq!(isolations.len(), 1);
    assert_eq!(isolations[0].advance.sealed, vec![generation(1)]);
    assert_eq!(isolations[0].fenced.len(), 1);
    assert_eq!(isolations[0].fenced[0].generation, generation(2));
    assert_eq!(isolations[0].advance.opened, generation(3));
    assert_eq!(
        journal
            .analysis_summary()
            .unwrap()
            .continue_value()
            .expect("summary must complete")
            .namespace_count,
        0
    );
}

#[test]
fn an_isolation_that_cannot_make_the_open_succeed_commits_nothing() {
    let project = Project::new();
    publish_unselected(&project.journal, &code(0x28));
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
    publish_unselected(&project.journal, &code(0x2c));
    let Project { directory, journal } = project;
    drop(journal);
    put(&directory, "derived-owners-g1", &[0x44; 63], b"damaged");
    put(
        &directory,
        "derived-owners-g2",
        &[0x55; EDITION_SOURCE_KEY_LENGTH + NAMESPACE_DIGEST_LENGTH],
        b"",
    );
    let before = (
        rows(&directory, STATE),
        family(&directory, 1),
        family(&directory, 2),
    );

    let refused = open(&directory).unwrap_err();

    assert!(matches!(refused, JournalError::Derived(_)), "{refused:?}");
    assert_eq!(
        (
            rows(&directory, STATE),
            family(&directory, 1),
            family(&directory, 2)
        ),
        before,
        "the seal of the first family is not committed while the second family still refuses the open"
    );
}

#[test]
fn an_index_row_that_names_no_namespace_is_not_blamed_on_any_namespace() {
    let (directory, damaged, _) = two_published();
    damage_namespace(&directory, damaged, Damage::HeaderValue);
    put(
        &directory,
        "derived-owners-g1",
        &[0x55; EDITION_SOURCE_KEY_LENGTH + NAMESPACE_DIGEST_LENGTH],
        b"",
    );
    let before = rows(&directory, STATE);

    let refused = open(&directory).unwrap_err();

    assert!(matches!(refused, JournalError::Derived(_)), "{refused:?}");
    assert_eq!(
        rows(&directory, STATE),
        before,
        "an orphan row has no owner to fence, so nothing is fenced around it"
    );
}

#[test]
fn a_resource_limit_on_a_sound_store_is_never_a_reason_to_seal() {
    let (directory, _) = published(0x28);
    let before = (rows(&directory, STATE), family(&directory, 1));

    let journal = open_with(
        &directory,
        ResourceBounds::builder()
            .derived_cache_size_bytes(1)
            .build(),
    )
    .expect("a byte limit below the catalogue never refuses the open");

    assert!(journal.family_isolations().is_empty(), "nothing was sealed");
    drop(journal);
    assert_eq!((rows(&directory, STATE), family(&directory, 1)), before);
}

fn is_cache_size_limit(refused: &JournalError) -> bool {
    matches!(
        refused,
        JournalError::Derived(DerivedError::CatalogOverLimit(refusal))
            if refusal.figure != precision_journal::CatalogFigure::Namespaces
    )
}

#[test]
fn a_seal_the_bounds_do_not_admit_is_refused_with_its_cause_and_changes_nothing() {
    let (directory, _) = published(0x28);
    put(&directory, "derived-namespaces-g1", b"short", b"damaged");
    let before = (rows(&directory, STATE), family(&directory, 1));

    let refused = open_with(
        &directory,
        ResourceBounds::builder()
            .derived_cache_size_bytes(1)
            .build(),
    )
    .unwrap_err();

    assert!(
        is_cache_size_limit(&refused),
        "the sealed bytes stay counted, so a bound below them refuses the transition: {refused:?}"
    );
    assert_eq!((rows(&directory, STATE), family(&directory, 1)), before);
}

#[test]
fn a_root_that_claims_a_huge_total_is_damage_and_not_a_resource_limit() {
    let (directory, _) = published(0x28);
    let root = rows(&directory, "derived-catalog-g1").remove(0);
    let text = String::from_utf8(root.1).unwrap();
    let field = "\"cumulative_bytes\":";
    let total: u64 = text
        .split(field)
        .nth(1)
        .unwrap()
        .split(|character: char| !character.is_ascii_digit())
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let tampered = text.replacen(
        &format!("{field}{total}"),
        &format!("{field}{}", 1_u64 << 50),
        1,
    );
    put(
        &directory,
        "derived-catalog-g1",
        &root.0,
        tampered.as_bytes(),
    );

    let refused = match open(&directory) {
        Ok(journal) => panic!("opened: {:?}", journal.family_isolations()),
        Err(refused) => refused,
    };

    assert!(
        matches!(
            refused,
            JournalError::Derived(DerivedError::CumulativeBytesMismatch { .. })
        ),
        "the bounds apply to the total the rows prove, not to the total the root claims: {refused:?}"
    );
}
