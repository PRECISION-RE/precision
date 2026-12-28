//! A shared store stays held while any owner lives, and is released when the last owner drops it.

use precision_store::{SharedStore, Store, StoreRead, StoreWriter, TableName};
use precision_store_redb::RedbStore;

const ROWS: TableName<'static> = precision_store::table_name!("shared-rows");

fn path(directory: &tempfile::TempDir) -> std::path::PathBuf {
    directory.path().join("shared.redb")
}

#[test]
fn the_store_stays_held_while_one_owner_remains_and_is_released_with_the_last() {
    let directory = tempfile::tempdir().unwrap();
    let first = SharedStore::<RedbStore>::open(&path(&directory)).unwrap();
    let second = first.share();

    drop(first);
    assert!(
        RedbStore::open(&path(&directory)).is_err(),
        "an owner remains, so the store is still held"
    );
    drop(second);
    assert!(
        RedbStore::open(&path(&directory)).is_ok(),
        "the last owner released the store"
    );
}

#[test]
fn every_owner_reads_what_any_owner_committed() {
    let directory = tempfile::tempdir().unwrap();
    let first = SharedStore::<RedbStore>::open(&path(&directory)).unwrap();
    let second = first.clone();
    let mut writer = first.write().unwrap();
    writer.put(ROWS, b"key", b"value").unwrap();
    writer.commit().unwrap();

    assert_eq!(
        second.read().unwrap().get(ROWS, b"key").unwrap(),
        Some(b"value".to_vec())
    );
}
