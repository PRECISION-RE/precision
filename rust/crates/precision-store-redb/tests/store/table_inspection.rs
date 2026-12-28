//! Noncreating inspection of a table: absence stays absent, staged creations are seen, kind and type mismatches
//! are reported as mismatches.

use precision_store::{Store, StoreError, StoreRead, StoreWriter, TableInspection, TableName};
use precision_store_redb::RedbStore;
use redb::{Database, MultimapTableDefinition, TableDefinition};

const ROWS: TableName<'static> = precision_store::table_name!("rows");
const ABSENT: TableName<'static> = precision_store::table_name!("absent");

fn open() -> (tempfile::TempDir, std::path::PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("inspection.redb");
    (directory, path)
}

#[test]
fn a_missing_table_stays_missing_in_the_writer_and_creates_nothing_on_commit() {
    let (_directory, path) = open();
    let store = RedbStore::open(&path).unwrap();
    let writer = store.write().unwrap();
    assert_eq!(
        writer.inspect_table(ABSENT).unwrap(),
        TableInspection::Missing
    );
    assert_eq!(
        writer.inspect_table(ABSENT).unwrap(),
        TableInspection::Missing
    );
    writer.commit().unwrap();
    assert_eq!(
        store.read().unwrap().inspect_table(ABSENT).unwrap(),
        TableInspection::Missing
    );
}

#[test]
fn a_staged_creation_is_seen_by_the_writer_that_made_it_and_its_deletion_leaves_it_empty() {
    let (_directory, path) = open();
    let store = RedbStore::open(&path).unwrap();
    let mut writer = store.write().unwrap();
    writer.put(ROWS, b"key", b"value").unwrap();
    assert_eq!(
        writer.inspect_table(ROWS).unwrap(),
        TableInspection::Populated
    );
    writer.delete(ROWS, b"key").unwrap();
    assert_eq!(writer.inspect_table(ROWS).unwrap(), TableInspection::Empty);
    writer.commit().unwrap();
    assert_eq!(
        store.read().unwrap().inspect_table(ROWS).unwrap(),
        TableInspection::Empty
    );
}

#[test]
fn present_empty_is_distinguished_from_missing_and_from_populated() {
    let (_directory, path) = open();
    let store = RedbStore::open(&path).unwrap();
    let mut writer = store.write().unwrap();
    writer.put(ROWS, b"key", b"value").unwrap();
    writer.commit().unwrap();
    let reader = store.read().unwrap();
    assert_eq!(
        reader.inspect_table(ROWS).unwrap(),
        TableInspection::Populated
    );
    assert_eq!(
        reader.inspect_table(ABSENT).unwrap(),
        TableInspection::Missing
    );
}

#[test]
fn a_multimap_table_of_the_name_is_a_mismatch_in_the_snapshot_and_the_writer() {
    let (_directory, path) = open();
    {
        let database = Database::create(&path).unwrap();
        let transaction = database.begin_write().unwrap();
        {
            let mut multimap = transaction
                .open_multimap_table(MultimapTableDefinition::<&[u8], &[u8]>::new("rows"))
                .unwrap();
            multimap
                .insert(b"key".as_slice(), b"value".as_slice())
                .unwrap();
        }
        transaction.commit().unwrap();
    }
    let store = RedbStore::open(&path).unwrap();
    let reader = store.read().unwrap();
    assert_eq!(
        reader.inspect_table(ROWS).unwrap(),
        TableInspection::Mismatched
    );
    assert!(matches!(
        reader
            .snapshot_values()
            .unwrap()
            .visit_value(ROWS, b"key", &mut |_| panic!(
                "mismatched table exposed a value"
            )),
        Err(StoreError::Backend(_)),
    ));
    let writer = store.write().unwrap();
    assert_eq!(
        writer.inspect_table(ROWS).unwrap(),
        TableInspection::Mismatched
    );
    writer.commit().unwrap();
}

#[test]
fn a_table_of_other_key_and_value_types_is_a_mismatch_and_is_left_unchanged() {
    let (_directory, path) = open();
    {
        let database = Database::create(&path).unwrap();
        let transaction = database.begin_write().unwrap();
        {
            let mut typed = transaction
                .open_table(TableDefinition::<u64, u64>::new("rows"))
                .unwrap();
            typed.insert(1_u64, 2_u64).unwrap();
        }
        transaction.commit().unwrap();
    }
    let store = RedbStore::open(&path).unwrap();
    assert_eq!(
        store.read().unwrap().inspect_table(ROWS).unwrap(),
        TableInspection::Mismatched
    );
    let writer = store.write().unwrap();
    assert_eq!(
        writer.inspect_table(ROWS).unwrap(),
        TableInspection::Mismatched
    );
    writer.commit().unwrap();
    assert_eq!(
        store.read().unwrap().inspect_table(ROWS).unwrap(),
        TableInspection::Mismatched
    );
}
