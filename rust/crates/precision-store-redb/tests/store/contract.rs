//! The store contract: transactions, snapshots, persistence and the single writer.

use precision_store::{OpenError, Store, StoreRead, StoreWriter, TableName};
use precision_store_redb::RedbStore;

const LETTERS: TableName<'static> = precision_store::table_name!("letters");
const NUMBERS: TableName<'static> = precision_store::table_name!("numbers");

fn open() -> (tempfile::TempDir, RedbStore) {
    let directory = tempfile::tempdir().unwrap();
    let store = RedbStore::open(&directory.path().join("state.redb")).unwrap();
    (directory, store)
}

fn commit(store: &RedbStore, entries: &[(&[u8], &[u8])]) {
    let mut writer = store.write().unwrap();
    for (key, value) in entries {
        writer.put(LETTERS, key, value).unwrap();
    }
    writer.commit().unwrap();
}

#[test]
fn committed_snapshot_identity_lasts_until_publication_and_never_crosses_an_open() {
    let (directory, store) = open();
    let retained = store.read().unwrap();
    let initial = retained.committed_snapshot().unwrap().clone();
    assert_eq!(store.read().unwrap().committed_snapshot(), Some(&initial));
    let mut tentative = store.write().unwrap();
    tentative.put(LETTERS, b"a", b"unpublished").unwrap();
    assert_eq!(tentative.committed_snapshot(), None);
    assert_eq!(store.read().unwrap().committed_snapshot(), Some(&initial));
    drop(tentative);
    assert_eq!(store.read().unwrap().committed_snapshot(), Some(&initial));

    commit(&store, &[(b"a", b"published")]);
    let latest = store.read().unwrap();
    let published = latest.committed_snapshot().unwrap().clone();
    assert_ne!(initial, published);
    assert_eq!(retained.get(LETTERS, b"a").unwrap(), None);
    assert_eq!(retained.committed_snapshot(), Some(&initial));
    assert_eq!(
        latest.get(LETTERS, b"a").unwrap().as_deref(),
        Some(b"published".as_slice())
    );
    assert_eq!(store.read().unwrap().committed_snapshot(), Some(&published));
    drop((retained, latest, store));

    let reopened = RedbStore::open(&directory.path().join("state.redb")).unwrap();
    let current = reopened.read().unwrap();
    assert_ne!(current.committed_snapshot().unwrap(), &published);
    let (_other_directory, other) = open();
    assert_ne!(
        other.read().unwrap().committed_snapshot(),
        current.committed_snapshot()
    );
}

#[test]
fn a_committed_value_is_read_back() {
    let (_directory, store) = open();
    commit(&store, &[(b"a", b"one")]);
    let reader = store.read().unwrap();
    assert_eq!(reader.get(LETTERS, b"a").unwrap(), Some(b"one".to_vec()));
    assert_eq!(reader.get(LETTERS, b"b").unwrap(), None);
}

#[test]
fn a_table_that_was_never_written_reads_as_empty() {
    let (_directory, store) = open();
    let reader = store.read().unwrap();
    assert_eq!(reader.get(NUMBERS, b"a").unwrap(), None);
    assert_eq!(reader.scan_from(NUMBERS, b"", 10).unwrap(), []);
    assert_eq!(reader.last(NUMBERS).unwrap(), None);
}

#[test]
fn tables_are_independent() {
    let (_directory, store) = open();
    let mut writer = store.write().unwrap();
    writer.put(LETTERS, b"k", b"letter").unwrap();
    writer.put(NUMBERS, b"k", b"number").unwrap();
    writer.commit().unwrap();
    let reader = store.read().unwrap();
    assert_eq!(reader.get(LETTERS, b"k").unwrap(), Some(b"letter".to_vec()));
    assert_eq!(reader.get(NUMBERS, b"k").unwrap(), Some(b"number".to_vec()));
}

#[test]
fn putting_again_replaces_and_deleting_removes() {
    let (_directory, store) = open();
    commit(&store, &[(b"a", b"one")]);
    commit(&store, &[(b"a", b"two")]);
    let mut writer = store.write().unwrap();
    writer.put(LETTERS, b"b", b"x").unwrap();
    writer.delete(LETTERS, b"b").unwrap();
    writer.delete(LETTERS, b"never-there").unwrap();
    writer.commit().unwrap();
    let reader = store.read().unwrap();
    assert_eq!(reader.get(LETTERS, b"a").unwrap(), Some(b"two".to_vec()));
    assert_eq!(reader.get(LETTERS, b"b").unwrap(), None);
}

#[test]
fn a_scan_starts_at_the_key_in_key_order_and_stops_at_the_limit() {
    let (_directory, store) = open();
    commit(
        &store,
        &[(b"d", b"4"), (b"a", b"1"), (b"c", b"3"), (b"b", b"2")],
    );
    let reader = store.read().unwrap();
    let keys = |start: &[u8], limit: usize| -> Vec<Vec<u8>> {
        reader
            .scan_from(LETTERS, start, limit)
            .unwrap()
            .into_iter()
            .map(|entry| entry.key().to_vec())
            .collect()
    };
    assert_eq!(keys(b"", 10), [b"a", b"b", b"c", b"d"]);
    assert_eq!(keys(b"b", 10), [b"b", b"c", b"d"]);
    assert_eq!(keys(b"bb", 10), [b"c", b"d"]);
    assert_eq!(keys(b"a", 2), [b"a", b"b"]);
    assert_eq!(keys(b"z", 10), Vec::<Vec<u8>>::new());
}

#[test]
fn a_range_stops_before_its_end_key_and_at_the_limit() {
    let (_directory, store) = open();
    commit(
        &store,
        &[(b"d", b"4"), (b"a", b"1"), (b"c", b"3"), (b"b", b"2")],
    );
    let reader = store.read().unwrap();
    let keys = |start: &[u8], end: &[u8], limit: usize| -> Vec<Vec<u8>> {
        reader
            .scan_range(LETTERS, start, end, limit)
            .unwrap()
            .into_iter()
            .map(|entry| entry.key().to_vec())
            .collect()
    };
    assert_eq!(keys(b"", b"c", 10), [b"a", b"b"]);
    assert_eq!(keys(b"b", b"d", 10), [b"b", b"c"]);
    assert_eq!(keys(b"a", b"z", 2), [b"a", b"b"]);
    assert_eq!(keys(b"b", b"b", 10), Vec::<Vec<u8>>::new());
}

#[test]
fn a_prefix_range_ends_before_the_successor_prefix() {
    let (_directory, store) = open();
    commit(
        &store,
        &[
            (b"ab", b"1"),
            (b"ab\x00", b"2"),
            (b"ab\xff", b"3"),
            (b"ac", b"4"),
        ],
    );
    let reader = store.read().unwrap();
    let keys: Vec<Vec<u8>> = reader
        .scan_range(LETTERS, b"ab", b"ac", 10)
        .unwrap()
        .into_iter()
        .map(|entry| entry.key().to_vec())
        .collect();
    assert_eq!(
        keys,
        [b"ab".to_vec(), b"ab\x00".to_vec(), b"ab\xff".to_vec()]
    );
}

#[test]
fn a_range_over_an_absent_table_or_an_empty_interval_reads_as_empty() {
    let (_directory, store) = open();
    commit(&store, &[(b"a", b"1")]);
    let reader = store.read().unwrap();
    assert_eq!(reader.scan_range(NUMBERS, b"", b"z", 10).unwrap(), []);
    assert_eq!(reader.scan_range(LETTERS, b"a", b"a", 10).unwrap(), []);
}

#[test]
fn the_last_entry_is_the_one_with_the_greatest_key() {
    let (_directory, store) = open();
    commit(&store, &[(b"b", b"2"), (b"c", b"3"), (b"a", b"1")]);
    let last = store.read().unwrap().last(LETTERS).unwrap().unwrap();
    assert_eq!(last.key(), b"c");
    assert_eq!(last.value(), b"3");
}

#[test]
fn a_writer_reads_its_own_changes_and_a_reader_does_not_until_the_commit() {
    let (_directory, store) = open();
    commit(&store, &[(b"a", b"old")]);
    let mut writer = store.write().unwrap();
    writer.put(LETTERS, b"a", b"new").unwrap();
    writer.put(LETTERS, b"b", b"fresh").unwrap();
    assert_eq!(writer.get(LETTERS, b"a").unwrap(), Some(b"new".to_vec()));
    assert_eq!(writer.last(LETTERS).unwrap().unwrap().key(), b"b");
    let before = store.read().unwrap();
    assert_eq!(before.get(LETTERS, b"a").unwrap(), Some(b"old".to_vec()));
    writer.commit().unwrap();
    assert_eq!(before.get(LETTERS, b"a").unwrap(), Some(b"old".to_vec()));
    assert_eq!(before.get(LETTERS, b"b").unwrap(), None);
    let after = store.read().unwrap();
    assert_eq!(after.get(LETTERS, b"a").unwrap(), Some(b"new".to_vec()));
}

#[test]
fn dropping_a_writer_rolls_its_changes_back() {
    let (_directory, store) = open();
    commit(&store, &[(b"a", b"kept")]);
    {
        let mut writer = store.write().unwrap();
        writer.put(LETTERS, b"a", b"lost").unwrap();
        writer.put(LETTERS, b"b", b"lost").unwrap();
    }
    let reader = store.read().unwrap();
    assert_eq!(reader.get(LETTERS, b"a").unwrap(), Some(b"kept".to_vec()));
    assert_eq!(reader.get(LETTERS, b"b").unwrap(), None);
}

#[test]
fn committed_data_survives_closing_and_reopening() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.redb");
    {
        let store = RedbStore::open(&path).unwrap();
        commit(&store, &[(b"a", b"durable")]);
    }
    let reopened = RedbStore::open(&path).unwrap();
    assert_eq!(
        reopened.read().unwrap().get(LETTERS, b"a").unwrap(),
        Some(b"durable".to_vec())
    );
}

#[test]
fn a_second_open_while_the_store_is_held_is_refused_with_the_typed_outcome() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.redb");
    let first = RedbStore::open(&path).unwrap();
    assert!(matches!(
        RedbStore::open(&path),
        Err(OpenError::AlreadyOpen)
    ));
    drop(first);
    assert!(RedbStore::open(&path).is_ok());
}

#[test]
fn values_of_a_few_megabytes_round_trip() {
    let (_directory, store) = open();
    let value = vec![0xAB_u8; 3 * 1024 * 1024];
    let mut writer = store.write().unwrap();
    writer.put(LETTERS, b"big", &value).unwrap();
    writer.commit().unwrap();
    assert_eq!(
        store.read().unwrap().get(LETTERS, b"big").unwrap(),
        Some(value)
    );
}
