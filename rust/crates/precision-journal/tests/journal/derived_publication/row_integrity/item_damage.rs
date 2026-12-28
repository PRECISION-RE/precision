//! Each item carries the identity of its production. Damage to one item must stay local even when
//! the production is pending or selected, and the original rows must survive the isolation.

use super::super::counting_store::{
    CLAIM_KIND_TAG, EDITION_SOURCE_KEY_LENGTH, READ_KIND_TAG, REFERENCE_KIND_TAG, REFUSAL_KIND_TAG,
    RETURN_QUERY_KIND_TAG, RETURN_READ_KIND_TAG,
};
use super::super::support::{chained_code, closed, publish_fixture_with_a_refusal, select_request};
use super::{Edit, apply_edits, production_key, publish_reads, stored};
use crate::common::{Project, open_journal, status_evidence};
use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;
use precision_journal::{
    DerivedError, FamilyIsolation, JournalError, NamespaceState, PendingCause,
};
use precision_resource_bounds::ResourceBounds;
use precision_store::{KeyValue, Store};
use precision_store_redb::RedbStore;

const ITEMS: &str = "derived-items-g1";
const KINDS: [u8; 6] = [
    CLAIM_KIND_TAG,
    READ_KIND_TAG,
    REFERENCE_KIND_TAG,
    RETURN_READ_KIND_TAG,
    RETURN_QUERY_KIND_TAG,
    REFUSAL_KIND_TAG,
];

fn populated(selected: bool, pending: bool) -> (Project, NamespaceId) {
    let project = Project::new();
    let mut fixture = crate::common::native_publication::native_fixture(&chained_code(3));
    fixture.qualification.refusals.push(
        precision_claims::NativeQualificationRefusal::UnprovenRoot {
            address: precision_binary_model::VirtualAddress::new(
                precision_fixtures::SMALL_IMAGE_TEXT_ADDRESS + 0x10,
            ),
        },
    );
    let recipe = publish_fixture_with_a_refusal(&project.journal, fixture);
    configure(project, recipe, selected, pending)
}

fn configure(
    project: Project,
    recipe: precision_journal::DerivedRecipe,
    selected: bool,
    pending: bool,
) -> (Project, NamespaceId) {
    let namespace = recipe.namespace().unwrap();
    if selected {
        project
            .journal
            .append(&select_request(&recipe))
            .unwrap()
            .continue_value()
            .expect("selection completed");
    }
    if pending {
        let capability = project.journal.register_native_producer(recipe).unwrap();
        let revision = status_evidence(&project.journal).analysis.revision;
        project
            .journal
            .producer_pending(&capability, revision, PendingCause::ChangedReads)
            .unwrap()
            .continue_value()
            .expect("pending publication completed");
    }
    let status = status_evidence(&project.journal);
    assert_eq!(status.analysis.selected, usize::from(selected));
    let state = &status.namespaces[&namespace].state;
    if pending {
        assert!(matches!(
            state,
            NamespaceState::Pending {
                cause: PendingCause::ChangedReads
            }
        ));
    } else {
        assert_eq!(*state, NamespaceState::Current);
    }
    (project, namespace)
}

/// Changing a committed value breaks the production digest. Only the writer's reverse lookup
/// can then identify the rejected Claim object at its own key.
fn assert_claim_shape(report: &FamilyIsolation, key: &[u8]) {
    use precision_claims::Claim;
    use precision_journal::StoredModelRefusal;
    use precision_wire_model::SourceModel;
    use std::error::Error;

    let JournalError::Derived(DerivedError::ContentDigestMismatch { namespace, .. }) =
        &*report.cause
    else {
        panic!("unexpected initial refusal {:?}", report.cause);
    };
    let fault = &report.fenced[0];
    assert_eq!(namespace, &fault.namespace);
    let JournalError::Derived(DerivedError::StoredClaimShape(proof)) = &*fault.cause else {
        panic!("unexpected indexed refusal {:?}", fault.cause);
    };
    assert_eq!(proof.generation(), &fault.generation);
    assert_eq!(proof.namespace(), &fault.namespace);
    assert_eq!(proof.item_key(), &InputIdentity::of_content(key));
    let original = proof
        .original()
        .source()
        .unwrap()
        .downcast_ref::<StoredModelRefusal<<Claim as SourceModel>::Error>>()
        .expect("the original stored Claim refusal");
    assert!(original.source.rejects_stored_shape());
}

/// Every case starts with the same closed, unmodified store.
fn assert_fenced(
    image: &[u8],
    namespace: NamespaceId,
    selected: bool,
    edits: &[Edit],
    wrong_claim: Option<&[u8]>,
) {
    let directory = tempfile::tempdir().unwrap();
    let path = Project::store_path(&directory);
    std::fs::write(&path, image).unwrap();
    let store = RedbStore::open(&path).unwrap();
    apply_edits(&store, edits);
    let original = stored(&store, ITEMS);
    let journal = open_journal(store, directory.path(), ResourceBounds::default())
        .unwrap()
        .continue_value()
        .expect("isolated open completed");
    let reports = journal.family_isolations();
    assert_eq!(reports.len(), 1);
    let report = &reports[0];
    assert_eq!(report.faults, Vec::new());
    assert_eq!(report.advance.sealed, Vec::new());
    assert_eq!(report.fenced.len(), 1);
    assert_eq!(report.fenced[0].namespace, namespace);
    if let Some(key) = wrong_claim {
        assert_claim_shape(report, key);
    }
    let status = status_evidence(&journal);
    assert_eq!(status.analysis.selected, usize::from(selected));
    assert!(!status.namespaces.contains_key(&namespace));
    drop(journal);

    let store = RedbStore::open(&path).unwrap();
    assert_eq!(stored(&store, ITEMS), original);
    let reopened = open_journal(store, directory.path(), ResourceBounds::default())
        .unwrap()
        .continue_value()
        .expect("second open completed");
    assert_eq!(reopened.family_isolations().len(), 0);
    let next = status_evidence(&reopened);
    assert_eq!(next.analysis.revision, status.analysis.revision);
    assert_eq!(next.analysis.selected, usize::from(selected));
    assert!(!next.namespaces.contains_key(&namespace));
    drop(reopened);
    let store = RedbStore::open(&path).unwrap();
    assert_eq!(stored(&store, ITEMS), original);
}

fn item(rows: &[KeyValue], kind: u8) -> &KeyValue {
    rows.iter()
        .find(|row| row.key().get(EDITION_SOURCE_KEY_LENGTH) == Some(&kind))
        .expect("the fixture must populate every item kind")
}

/// Claims use an identity suffix. The other kinds use a contiguous ordinal.
fn unused_key(source: &[u8], kind: u8, rows: &[KeyValue]) -> Vec<u8> {
    let mut key = source.to_vec();
    key.push(kind);
    if kind == CLAIM_KIND_TAG {
        key.extend_from_slice(InputIdentity::of_content(b"other claim").digest());
    } else {
        let beyond = u64::try_from(rows.len()).unwrap() + 1;
        key.extend_from_slice(&beyond.to_be_bytes());
    }
    assert!(rows.iter().all(|row| row.key() != key));
    key
}

fn noncanonical(row: &KeyValue) -> Edit {
    let mut bytes = row.value().to_vec();
    bytes.push(b' ');
    Edit::Put(ITEMS, row.key().to_vec(), bytes)
}

fn check_kinds(selected: bool, pending: bool) {
    let (project, namespace) = populated(selected, pending);
    let directory = closed(project);
    let path = Project::store_path(&directory);
    let store = RedbStore::open(&path).unwrap();
    let source = production_key(&store);
    let rows = stored(&store, ITEMS);
    drop(store);
    let image = std::fs::read(path).unwrap();
    let check = |edits: &[Edit]| assert_fenced(&image, namespace, selected, edits, None);

    for kind in KINDS {
        let row = item(&rows, kind);
        let delete = || Edit::Delete(ITEMS, row.key().to_vec());
        let extra = || {
            Edit::Put(
                ITEMS,
                unused_key(&source, kind, &rows),
                row.value().to_vec(),
            )
        };
        let other_kind = if kind == CLAIM_KIND_TAG {
            READ_KIND_TAG
        } else {
            CLAIM_KIND_TAG
        };
        let other = item(&rows, other_kind);
        assert_ne!(other.value(), row.value());
        eprintln!("selected={selected} pending={pending} kind={kind}");
        check(&[delete()]);
        check(&[extra()]);
        check(&[noncanonical(row)]);
        assert_fenced(
            &image,
            namespace,
            selected,
            &[Edit::Put(ITEMS, row.key().to_vec(), other.value().to_vec())],
            (kind == CLAIM_KIND_TAG).then_some(row.key()),
        );
        check(&[delete(), extra()]);
        let second = rows
            .iter()
            .find(|other| {
                other.key().get(EDITION_SOURCE_KEY_LENGTH) == Some(&kind)
                    && other.value() != row.value()
            })
            .unwrap_or_else(|| panic!("kind {kind} needs two distinct rows for the swap"));
        eprintln!("swap={kind} selected={selected} pending={pending}");
        check(&[
            Edit::Put(ITEMS, row.key().to_vec(), second.value().to_vec()),
            Edit::Put(ITEMS, second.key().to_vec(), row.value().to_vec()),
        ]);
    }
    check(&KINDS.map(|kind| noncanonical(item(&rows, kind))));
}

#[test]
fn current_item_damage_is_local_with_and_without_selection() {
    for selected in [false, true] {
        check_kinds(selected, false);
    }
}

#[test]
fn pending_item_damage_is_local_with_and_without_selection() {
    for selected in [false, true] {
        check_kinds(selected, true);
    }
}

#[test]
fn an_empty_production_cannot_acquire_a_row_of_any_kind() {
    let (donor, _) = populated(false, false);
    let donor = closed(donor);
    let rows = stored(
        &RedbStore::open(&Project::store_path(&donor)).unwrap(),
        ITEMS,
    );
    for selected in [false, true] {
        for pending in [false, true] {
            check_empty(&rows, selected, pending);
        }
    }
}

fn check_empty(rows: &[KeyValue], selected: bool, pending: bool) {
    let project = Project::new();
    let recipe = publish_reads(&project, &[]);
    let (project, namespace) = configure(project, recipe, selected, pending);
    let directory = closed(project);
    let path = Project::store_path(&directory);
    let store = RedbStore::open(&path).unwrap();
    let source = production_key(&store);
    assert_eq!(stored(&store, ITEMS), Vec::new());
    drop(store);
    let image = std::fs::read(path).unwrap();
    for kind in KINDS {
        eprintln!("empty={kind} selected={selected} pending={pending}");
        let row = item(rows, kind);
        let mut key = source.clone();
        key.extend_from_slice(&row.key()[EDITION_SOURCE_KEY_LENGTH..]);
        assert_fenced(
            &image,
            namespace,
            selected,
            &[Edit::Put(ITEMS, key, row.value().to_vec())],
            None,
        );
    }
}
