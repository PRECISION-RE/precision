//! A namespace is routed through one generation: its route is written when the namespace is created, counted in R,
//! and admission refuses a store whose namespace has no route, or whose route does not decode, with the bytes unchanged.

use precision_journal::{
    Journal, JournalError, PublicationOutcome, PublicationResources, StoreLayoutRefusal,
};
use precision_resource_bounds::ResourceBounds;
use precision_store::{Store, StoreRead, StoreWriter, TableName};
use precision_store_redb::RedbStore;

use super::counting_store::{EDITION_SOURCE_KEY_LENGTH, NAMESPACE_DIGEST_LENGTH};
use crate::common::Project;
use crate::common::native_publication::{NativeFixture, native_fixture};

/// The state key prefix of a namespace route.
const ROUTE_PREFIX: &[u8] = b"namespace-route/";

fn publish(project: &Project, fixture: &NativeFixture) -> Result<PublicationOutcome, JournalError> {
    let snapshot = project
        .journal
        .arbitration_snapshot()?
        .continue_value()
        .expect("snapshot completed");
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())?;
    Ok(project
        .journal
        .publish_namespace_fixture(
            &capability,
            snapshot.revision(),
            fixture.claims.clone(),
            fixture.certificate(&snapshot, &[])?,
            fixture.qualification.clone(),
            &PublicationResources::builder()
                .producer(&fixture.run)
                .build(),
        )?
        .continue_value()
        .expect("publication completed"))
}

/// Publishes one namespace, closes the journal, and returns the directory with the namespace's derived key.
fn published() -> (tempfile::TempDir, Vec<u8>) {
    let project = Project::new();
    let fixture = native_fixture(&[0xc3]);
    let namespace = fixture.recipe.namespace().unwrap();
    let outcome = publish(&project, &fixture).unwrap();
    assert!(
        matches!(outcome, PublicationOutcome::Stored { .. }),
        "{outcome:?}"
    );
    let Project { directory, journal } = project;
    drop(journal);
    let store = RedbStore::open(&Project::store_path(&directory)).unwrap();
    let reader = store.read().unwrap();
    let headers = reader
        .scan_from(
            TableName::new("derived-namespaces-g1").unwrap(),
            &[],
            usize::MAX,
        )
        .unwrap();
    let key = namespace.identity().digest().to_vec();
    let [control, production] = headers.as_slice() else {
        panic!("one logical namespace with one immutable production: {headers:?}");
    };
    assert_eq!(control.key().len(), NAMESPACE_DIGEST_LENGTH);
    assert_eq!(control.key(), key);
    assert_eq!(production.key().len(), EDITION_SOURCE_KEY_LENGTH);
    assert!(production.key().starts_with(&key));
    drop(reader);
    (directory, key)
}

/// The route key of the namespace whose derived key is `key`.
fn route_key(key: &[u8]) -> Vec<u8> {
    [ROUTE_PREFIX, key].concat()
}

/// The stored value of `key` in the state table, read on the closed store.
fn state(directory: &tempfile::TempDir, key: &[u8]) -> Option<Vec<u8>> {
    let store = RedbStore::open(&Project::store_path(directory)).unwrap();
    let reader = store.read().unwrap();
    reader.get(TableName::new("state").unwrap(), key).unwrap()
}

/// Writes, or deletes when `value` is `None`, a state row on the closed store.
fn write_state(directory: &tempfile::TempDir, key: &[u8], value: Option<&[u8]>) {
    let store = RedbStore::open(&Project::store_path(directory)).unwrap();
    let mut writer = store.write().unwrap();
    let table = TableName::new("state").unwrap();
    match value {
        Some(value) => writer.put(table, key, value).unwrap(),
        None => writer.delete(table, key).unwrap(),
    }
    writer.commit().unwrap();
}

/// Opens the journal on the directory, as after a restart.
fn reopen(directory: &tempfile::TempDir) -> Result<Journal<RedbStore>, JournalError> {
    let store = RedbStore::open(&Project::store_path(directory)).unwrap();
    Ok(
        crate::common::open_journal(store, directory.path(), ResourceBounds::default())?
            .continue_value()
            .expect("open completed"),
    )
}

#[test]
fn a_created_namespace_is_routed_through_the_first_generation() {
    let (directory, key) = published();
    assert_eq!(
        state(&directory, &route_key(&key)),
        Some(vec![1, 0, 0, 0, 0, 0, 0, 0, 1]),
        "the namespace route names generation one"
    );
    assert!(
        reopen(&directory).is_ok(),
        "a store whose route accounts for every namespace is admitted, with its route bytes counted in R"
    );
}

#[test]
fn a_namespace_without_its_route_refuses_the_store_unchanged() {
    let (directory, key) = published();
    write_state(&directory, &route_key(&key), None);
    let refused = reopen(&directory).err();
    assert!(
        matches!(
            &refused,
            Some(JournalError::StoreLayoutRefused {
                refusal: StoreLayoutRefusal::NamespaceWithoutRoute { count: 1 },
                ..
            })
        ),
        "a namespace without its route is refused, got {refused:?}"
    );
    assert_eq!(
        state(&directory, &route_key(&key)),
        None,
        "the store is left unchanged"
    );
}

#[test]
fn a_route_that_does_not_decode_refuses_the_store_with_its_bytes_unchanged() {
    let (directory, key) = published();
    let corrupt = vec![9, 0, 0, 0, 0, 0, 0, 0, 1];
    write_state(&directory, &route_key(&key), Some(&corrupt));
    assert!(
        matches!(
            reopen(&directory).err(),
            Some(JournalError::NamespaceRouteRefused { .. })
        ),
        "a route of an unknown version is refused"
    );
    assert_eq!(state(&directory, &route_key(&key)), Some(corrupt));
}
