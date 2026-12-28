//! Full namespace reads find every item or index row the namespace header does not account for. The rows name their
//! namespace, so the damage is blamed on it alone: the namespace is fenced and the open goes on, with the refusal the
//! read raised kept as the cause of the fence.

use precision_claims::ReadSelector;
use precision_journal::{DerivedError, FamilyIsolation, JournalError, PublicationResources};
use precision_resource_bounds::ResourceBounds;
use precision_store::{KeyValue, Store, StoreRead, StoreWriter, TableName};
use precision_store_redb::RedbStore;

use super::counting_store::{
    CLAIM_KIND_TAG, EDITION_SOURCE_KEY_LENGTH, NAMESPACE_DIGEST_LENGTH, READ_KIND_TAG,
};
use super::support::{extra_element_key, misstate_unsigned_field, only_production_key};
use crate::common::Project;
use crate::common::native_publication::native_fixture;

mod item_damage;

enum Edit {
    Delete(&'static str, Vec<u8>),
    Put(&'static str, Vec<u8>, Vec<u8>),
}

/// A published namespace: the zero-claim fixture publishes a header with no item or index rows.
fn published_project() -> Project {
    published_with_reads(&[])
}

/// A published namespace whose read certificate holds the given selectors.
fn published_with_reads(selectors: &[ReadSelector]) -> Project {
    let project = Project::new();
    publish_reads(&project, selectors);
    project
}

fn publish_reads(
    project: &Project,
    selectors: &[ReadSelector],
) -> precision_journal::DerivedRecipe {
    let fixture = native_fixture(&[0xc3]);
    let snapshot = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    project
        .journal
        .publish_namespace_fixture(
            &capability,
            snapshot.revision(),
            fixture.claims.clone(),
            fixture.certificate(&snapshot, selectors).unwrap(),
            fixture.qualification.clone(),
            &PublicationResources::builder()
                .producer(&fixture.run)
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("publication completed");
    fixture.recipe
}

fn stored(store: &RedbStore, table: &'static str) -> Vec<KeyValue> {
    let reader = store.read().unwrap();
    reader
        .scan_from(TableName::new(table).unwrap(), &[], usize::MAX)
        .unwrap()
}

fn production_key(store: &RedbStore) -> Vec<u8> {
    let control = stored(store, "derived-namespaces-g1")
        .into_iter()
        .find(|row| row.key().len() == NAMESPACE_DIGEST_LENGTH)
        .expect("the fixture has a namespace control");
    only_production_key(&store.read().unwrap(), control.key())
}

fn read_row(store: &RedbStore) -> KeyValue {
    stored(store, "derived-items-g1")
        .into_iter()
        .find(|row| row.key().get(EDITION_SOURCE_KEY_LENGTH) == Some(&READ_KIND_TAG))
        .expect("the fixture has a stored read")
}

/// Closes the journal, computes the edits from the stored rows, applies them, and reopens the journal.
fn damaged_reopen(
    project: Project,
    edits: impl FnOnce(&RedbStore) -> Vec<Edit>,
) -> Result<precision_journal::Journal<RedbStore>, JournalError> {
    let Project { directory, journal } = project;
    drop(journal);
    let path = Project::store_path(&directory);
    let store = RedbStore::open(&path).unwrap();
    let edits = edits(&store);
    apply_edits(&store, &edits);
    drop(store);
    Ok(crate::common::open_journal(
        RedbStore::open(&path).unwrap(),
        directory.path(),
        ResourceBounds::default(),
    )?
    .continue_value()
    .expect("open completed"))
}

fn apply_edits(store: &RedbStore, edits: &[Edit]) {
    let mut writer = store.write().unwrap();
    for edit in edits {
        match edit {
            Edit::Put(table, key, value) => writer
                .put(TableName::new(table).unwrap(), key, value)
                .unwrap(),
            Edit::Delete(table, key) => writer.delete(TableName::new(table).unwrap(), key).unwrap(),
        }
    }
    writer.commit().unwrap();
}

/// The refusal of the reopen.
fn refused_reopen(project: Project, edits: impl FnOnce(&RedbStore) -> Vec<Edit>) -> JournalError {
    damaged_reopen(project, edits).unwrap_err()
}

/// The isolation the reopen made: the one namespace of the project is fenced, and the refusal that led to it is kept.
fn fenced_reopen(project: Project, edits: impl FnOnce(&RedbStore) -> Vec<Edit>) -> FamilyIsolation {
    let journal = damaged_reopen(project, edits).unwrap();
    let mut isolations = journal.family_isolations();
    assert_eq!(isolations.len(), 1);
    let isolation = isolations.remove(0);
    assert_eq!(isolation.fenced.len(), 1);
    assert_eq!(isolation.faults, Vec::new());
    assert_eq!(
        journal
            .analysis_summary()
            .unwrap()
            .continue_value()
            .expect("summary completed")
            .namespace_count,
        0
    );
    isolation
}

#[test]
fn an_injected_read_row_fences_its_namespace_at_the_next_full_read() {
    let isolation = fenced_reopen(published_project(), |store| {
        let mut key = production_key(store);
        key.push(READ_KIND_TAG);
        key.extend_from_slice(&[0; 8]);
        vec![Edit::Put("derived-items-g1", key, b"{}".to_vec())]
    });
    assert!(matches!(
        &*isolation.cause,
        JournalError::Derived(DerivedError::ContentDigestMismatch { .. })
    ));
}

#[test]
fn an_injected_claim_row_fences_its_namespace_at_the_next_full_read() {
    let isolation = fenced_reopen(published_project(), |store| {
        let mut key = production_key(store);
        key.push(CLAIM_KIND_TAG);
        key.extend_from_slice(&[0xab; NAMESPACE_DIGEST_LENGTH]);
        vec![Edit::Put("derived-items-g1", key, b"{}".to_vec())]
    });
    assert!(matches!(
        &*isolation.cause,
        JournalError::Derived(DerivedError::ContentDigestMismatch { .. })
    ));
}

#[test]
fn an_injected_owner_row_fences_the_namespace_it_names() {
    let isolation = fenced_reopen(published_project(), |store| {
        let mut key = vec![0xab; NAMESPACE_DIGEST_LENGTH];
        key.extend_from_slice(&production_key(store));
        vec![Edit::Put("derived-owners-g1", key, Vec::new())]
    });
    assert!(matches!(
        &*isolation.cause,
        JournalError::Derived(DerivedError::IndexRowCountMismatch { table, .. })
            if table == "derived-owners-g1"
    ));
    assert!(matches!(
        &*isolation.fenced[0].cause,
        JournalError::Derived(DerivedError::UnaccountedIndexRow { .. })
    ));
}

#[test]
fn an_injected_element_row_fences_the_namespace_it_names() {
    let isolation = fenced_reopen(published_project(), |store| {
        let key = extra_element_key(&production_key(store));
        vec![Edit::Put("derived-elements-g1", key, Vec::new())]
    });
    assert!(matches!(
        &*isolation.cause,
        JournalError::Derived(DerivedError::IndexRowCountMismatch { table, .. })
            if table == "derived-elements-g1"
    ));
    assert!(matches!(
        &*isolation.fenced[0].cause,
        JournalError::Derived(DerivedError::UnaccountedIndexRow { .. })
    ));
}

#[test]
fn a_deleted_read_row_fences_its_namespace_at_the_next_full_read() {
    let isolation = fenced_reopen(published_with_reads(&[ReadSelector::Policy]), |store| {
        let read = read_row(store);
        vec![Edit::Delete("derived-items-g1", read.key().to_vec())]
    });
    assert!(matches!(
        &*isolation.cause,
        JournalError::Derived(DerivedError::ContentDigestMismatch { .. })
    ));
}

#[test]
fn a_noncanonical_read_row_fences_its_namespace_at_the_next_full_read() {
    let isolation = fenced_reopen(published_with_reads(&[ReadSelector::Policy]), |store| {
        let read = read_row(store);
        let mut tampered = read.value().to_vec();
        tampered.push(b' ');
        vec![Edit::Put("derived-items-g1", read.key().to_vec(), tampered)]
    });
    assert!(matches!(
        &*isolation.cause,
        JournalError::Derived(DerivedError::ContentDigestMismatch { .. })
    ));
}

#[test]
fn an_injected_root_total_is_refused_at_the_next_full_read() {
    let refused = refused_reopen(published_project(), |store| {
        let root = stored(store, "derived-catalog-g1").remove(0);
        let text = String::from_utf8(root.value().to_vec()).unwrap();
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
            &format!("{field}{}", total + 1),
            1,
        );
        vec![Edit::Put(
            "derived-catalog-g1",
            root.key().to_vec(),
            tampered.into_bytes(),
        )]
    });
    assert!(matches!(
        refused,
        JournalError::Derived(DerivedError::CumulativeBytesMismatch { .. })
    ));
}

fn assert_misstated_measure_breaks_edition_identity(field: &str) {
    let mut expected_edition = None;
    let isolation = fenced_reopen(published_project(), |store| {
        let key = production_key(store);
        let digest = key[NAMESPACE_DIGEST_LENGTH..].try_into().unwrap();
        expected_edition = Some(precision_binary_model::InputIdentity::from_digest(digest));
        let table = "derived-namespaces-g1";
        let stored = store
            .read()
            .unwrap()
            .get(TableName::new(table).unwrap(), &key)
            .unwrap()
            .expect("the fixture has a complete production");
        vec![Edit::Put(
            table,
            key,
            misstate_unsigned_field(&stored, field),
        )]
    });
    let JournalError::Derived(DerivedError::StoredRow(source)) = &*isolation.cause else {
        panic!(
            "editing {field} must break the production identity: {:?}",
            isolation.cause
        );
    };
    let detail = source.to_string();
    let expected = expected_edition.unwrap();
    assert!(detail.starts_with("production identity "), "{detail}");
    assert!(
        detail.ends_with(&format!(" differs from requested {expected}")),
        "{detail}"
    );
}

#[test]
fn a_header_that_misstates_its_retained_memory_fences_its_namespace() {
    assert_misstated_measure_breaks_edition_identity("memory");
}

#[test]
fn a_header_that_misstates_its_row_bytes_fences_its_namespace() {
    assert_misstated_measure_breaks_edition_identity("bytes");
}

#[test]
fn a_header_without_memory_under_the_current_tag_is_fenced_as_local_damage() {
    use super::support::{call_then_memory_code, call_then_memory_code_with_operand};
    let project = Project::new();
    for code in [
        call_then_memory_code(),
        call_then_memory_code_with_operand(0x31),
    ] {
        super::support::publish_unselected(&project.journal, &code);
    }
    let reopened = damaged_reopen(project, |store| {
        let header = stored(store, "derived-namespaces-g1")
            .into_iter()
            .find(|row| row.key().len() == 64)
            .expect("the fixture contains a complete production");
        let text = String::from_utf8(header.value().to_vec()).unwrap();
        let start = text.find("\"memory\":").unwrap();
        let end = start + text[start..].find(',').unwrap() + 1;
        let stripped = format!("{}{}", &text[..start], &text[end..]);
        vec![Edit::Put(
            "derived-namespaces-g1",
            header.key().to_vec(),
            stripped.into_bytes(),
        )]
    })
    .expect("a header of one namespace never refuses the project");

    let isolations = reopened.family_isolations();
    assert_eq!(isolations.len(), 1);
    assert_eq!(
        isolations[0].fenced.len(),
        1,
        "that namespace alone is fenced"
    );
    assert!(
        matches!(
            &*isolations[0].cause,
            JournalError::Derived(DerivedError::StoredRow(_))
        ),
        "{:?}",
        isolations[0].cause
    );
    assert_eq!(
        reopened
            .analysis_summary()
            .unwrap()
            .continue_value()
            .expect("summary completed")
            .namespace_count,
        1,
        "the other namespace is still served"
    );
}
