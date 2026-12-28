//! The store schema version recorded when a store is created and checked when it is opened.

use std::error::Error;

use precision_journal::constants::{SCHEMA_KEY, STATE_TABLE};
use precision_journal::{Journal, JournalError, StoreSchemaVersion};
use precision_resource_bounds::ResourceBounds;
use precision_store::{Store, StoreRead, StoreWriter};
use precision_store_redb::RedbStore;

fn open_store(directory: &tempfile::TempDir) -> RedbStore {
    RedbStore::open(&directory.path().join("state.redb")).unwrap()
}

fn open_journal(
    store: RedbStore,
    root: &std::path::Path,
) -> Result<std::ops::ControlFlow<(), Journal<RedbStore>>, JournalError> {
    let bounds = ResourceBounds::default();
    let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
    Journal::open(store, root, bounds, &memory, &|| Ok(()))
}

fn recorded_schema(store: &RedbStore) -> Vec<u8> {
    store
        .read()
        .unwrap()
        .get(STATE_TABLE, SCHEMA_KEY)
        .unwrap()
        .unwrap()
}

fn overwrite_schema(store: &RedbStore, text: &[u8]) {
    let mut writer = store.write().unwrap();
    writer.put(STATE_TABLE, SCHEMA_KEY, text).unwrap();
    writer.commit().unwrap();
}

#[test]
fn checkpoint_typed_stop_prevents_schema_initialization() {
    let directory = tempfile::tempdir().unwrap();
    let store = open_store(&directory);
    let bounds = ResourceBounds::default();
    let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        let opened = Journal::open(store, directory.path(), bounds, &memory, &|| {
            assert_eq!(capture.capture(), Ok(true));
            Ok(())
        });
        assert!(matches!(opened, Ok(std::ops::ControlFlow::Break(()))));
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
        if source.kind() == std::io::ErrorKind::Interrupted)
    );
    let store = open_store(&directory);
    assert!(
        store
            .read()
            .unwrap()
            .get(STATE_TABLE, SCHEMA_KEY)
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_new_store_records_the_current_schema_version() {
    let directory = tempfile::tempdir().unwrap();
    let store = open_store(&directory);
    let std::ops::ControlFlow::Continue(journal) = open_journal(store, directory.path()).unwrap()
    else {
        panic!("unexpected stop")
    };
    drop(journal);

    let store = open_store(&directory);
    assert_eq!(
        recorded_schema(&store),
        StoreSchemaVersion::current().to_string().into_bytes()
    );
}

#[test]
fn a_store_of_the_current_schema_opens_again() {
    let directory = tempfile::tempdir().unwrap();
    let std::ops::ControlFlow::Continue(journal) =
        open_journal(open_store(&directory), directory.path()).unwrap()
    else {
        panic!("unexpected stop")
    };
    drop(journal);
    assert!(matches!(
        open_journal(open_store(&directory), directory.path()),
        Ok(std::ops::ControlFlow::Continue(_))
    ));
}

#[test]
fn a_store_of_a_newer_schema_is_refused_naming_both_versions() {
    let directory = tempfile::tempdir().unwrap();
    let store = open_store(&directory);
    overwrite_schema(&store, b"999.0.0");

    let error = open_journal(store, directory.path()).unwrap_err();

    assert!(matches!(
        error,
        JournalError::SchemaTooNew { found, supported }
            if found == "999.0.0" && supported == StoreSchemaVersion::current().to_string()
    ));
}

#[test]
fn a_schema_version_that_is_not_a_version_is_refused() {
    for text in [b"not a version".as_slice(), &[0xFF, 0xFE]] {
        let directory = tempfile::tempdir().unwrap();
        let store = open_store(&directory);
        overwrite_schema(&store, text);
        let error = open_journal(store, directory.path()).unwrap_err();
        if std::str::from_utf8(text).is_err() {
            assert!(matches!(error, JournalError::SchemaEncoding(_)));
            assert!(
                error
                    .source()
                    .unwrap()
                    .downcast_ref::<std::str::Utf8Error>()
                    .is_some()
            );
        } else {
            assert!(matches!(error, JournalError::SchemaVersion(_)));
            assert!(
                error
                    .source()
                    .unwrap()
                    .downcast_ref::<semver::Error>()
                    .is_some()
            );
        }
    }
}
