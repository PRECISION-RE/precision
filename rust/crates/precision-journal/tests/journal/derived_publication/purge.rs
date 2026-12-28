//! A purge keeps values in the storage engine, including values adjacent to a removed prefix.

use precision_journal::constants::{CACHE_RESULTS_TABLE, CACHE_SCAN_PAGE_SIZE, STATE_TABLE};
use precision_journal::{DerivedDiscard, JournalError};
use precision_store::{Store, StoreError, StoreRead, StoreWriter, TableInspection, TableName};

use super::counting_store::CountingStore;
use crate::common::Project;

const ITEMS: TableName<'static> = precision_store::table_name!("derived-items-g1");
const OTHER_ITEMS: TableName<'static> = precision_store::table_name!("derived-items-g2");
const ROUTE: &[u8] = b"namespace-route/";
const NEIGHBOUR: &[u8] = b"namespace-route0";
const ENTRIES: usize = CACHE_SCAN_PAGE_SIZE + 1;
/// Forces the first key through a page on its own.
const OVERSIZED_KEY_BYTES: usize = 96 * 1024;

#[test]
fn purge_counts_all_generations_and_discards_only_the_keys_in_scope_without_copying_values() {
    let directory = tempfile::tempdir().unwrap();
    let store = CountingStore::open(&Project::store_path(&directory)).unwrap();
    let mut writer = store.write().unwrap();
    let value = vec![0x5a; 1024];
    for index in 1..=ENTRIES {
        let key = index.to_be_bytes();
        writer.put(CACHE_RESULTS_TABLE, &key, &value).unwrap();
        writer.put(ITEMS, &key, &value).unwrap();
        writer
            .put(STATE_TABLE, &[ROUTE, &key].concat(), &value)
            .unwrap();
    }
    writer
        .put(CACHE_RESULTS_TABLE, &vec![0; OVERSIZED_KEY_BYTES], &value)
        .unwrap();
    for metadata in [
        b"derived-initialized".as_slice(),
        b"layout-selector",
        b"layout-control",
    ] {
        writer.put(STATE_TABLE, metadata, &value).unwrap();
    }
    writer.put(OTHER_ITEMS, b"other", &value).unwrap();
    writer.put(STATE_TABLE, NEIGHBOUR, &value).unwrap();
    writer.commit().unwrap();

    let mut writer = store.write().unwrap();
    let removed = DerivedDiscard::purge(&mut writer).unwrap();
    assert!(removed.initialized_marker);
    assert_eq!(
        DerivedDiscard::discard_layout_records(&mut writer).unwrap(),
        2
    );
    assert_eq!(
        DerivedDiscard::discard_layout_records(&mut writer).unwrap(),
        0
    );
    assert_eq!(removed.cache_results, ENTRIES + 1);
    assert_eq!(removed.items, ENTRIES + 1);
    assert_eq!(removed.namespace_routes, ENTRIES);
    assert_eq!(removed.rows(), 3 * ENTRIES + 2);
    assert_eq!(
        DerivedDiscard::purge(&mut writer).unwrap(),
        DerivedDiscard::default()
    );
    writer.commit().unwrap();
    assert_cache_pages(&store);
    assert!(store.copied_rows.lock().unwrap().is_empty());
    assert!(store.owned_scans.lock().unwrap().is_empty());
    assert!(
        !store
            .read_keys
            .lock()
            .unwrap()
            .iter()
            .any(|(table, key)| { table == STATE_TABLE.as_str() && key.as_slice() == NEIGHBOUR })
    );

    let reader = store.read().unwrap();
    assert_eq!(
        reader.inspect_table(ITEMS).unwrap(),
        TableInspection::Missing
    );
    assert_eq!(
        reader.inspect_table(OTHER_ITEMS).unwrap(),
        TableInspection::Missing
    );
    assert_eq!(
        reader.inspect_table(CACHE_RESULTS_TABLE).unwrap(),
        TableInspection::Empty
    );
    assert_eq!(reader.get(STATE_TABLE, NEIGHBOUR).unwrap(), Some(value));
}

/// The first key that does not fit is visited again after deleting the preceding page.
fn assert_cache_pages(store: &CountingStore) {
    let reads = store.read_keys.lock().unwrap();
    let mut keys = reads
        .iter()
        .filter(|(table, _)| table == CACHE_RESULTS_TABLE.as_str())
        .map(|(_, key)| key.as_slice());
    let oversized = keys.next().unwrap();
    assert_eq!(oversized.len(), OVERSIZED_KEY_BYTES);
    assert!(oversized.iter().all(|byte| *byte == 0));
    // The oversized key must travel alone. After that, a page holds exactly the row limit.
    assert_eq!(keys.next().unwrap(), 1_usize.to_be_bytes());
    for index in 1..=CACHE_SCAN_PAGE_SIZE {
        assert_eq!(keys.next().unwrap(), index.to_be_bytes());
    }
    for _ in 0..2 {
        assert_eq!(keys.next().unwrap(), ENTRIES.to_be_bytes());
    }
    assert!(keys.next().is_none());
}

#[test]
fn counting_a_family_preserves_the_read_failure_and_leaves_prior_deletions_uncommitted() {
    let directory = tempfile::tempdir().unwrap();
    let store = CountingStore::open(&Project::store_path(&directory)).unwrap();
    let mut writer = store.write().unwrap();
    writer
        .put(CACHE_RESULTS_TABLE, b"report", b"before")
        .unwrap();
    writer.put(ITEMS, b"item", b"claim").unwrap();
    writer.commit().unwrap();
    *store.failing_table.lock().unwrap() = Some(ITEMS.as_str().to_owned());
    let mut writer = store.write().unwrap();
    let failure = DerivedDiscard::purge(&mut writer).unwrap_err();
    assert!(matches!(failure, JournalError::Store(StoreError::Busy)));
    drop(writer);
    *store.failing_table.lock().unwrap() = None;
    let reader = store.read().unwrap();
    assert_eq!(
        reader.get(CACHE_RESULTS_TABLE, b"report").unwrap(),
        Some(b"before".to_vec())
    );
    assert_eq!(reader.get(ITEMS, b"item").unwrap(), Some(b"claim".to_vec()));
}
