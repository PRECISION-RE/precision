use precision_fixtures::all_table_rows;
#[cfg(feature = "fault-injection")]
use precision_journal::constants::{
    CHECKPOINTS_TABLE, ENTITIES_TABLE, JOURNAL_TABLE, MANIFEST_TABLE,
};
use precision_store::{KeyValue, Store};
#[cfg(feature = "fault-injection")]
use precision_store::{StoreRead, TableName};
use precision_store_redb::RedbStore;

/// Exact journal, entity, manifest and checkpoint rows from one coherent read.
#[cfg(feature = "fault-injection")]
pub(crate) fn canonical_rows(store: &RedbStore) -> [Vec<KeyValue>; 4] {
    table_rows(
        store,
        [
            JOURNAL_TABLE,
            ENTITIES_TABLE,
            MANIFEST_TABLE,
            CHECKPOINTS_TABLE,
        ],
    )
}

/// Exact requested tables from one coherent store read.
#[cfg(feature = "fault-injection")]
pub(crate) fn table_rows<const TABLE_COUNT: usize>(
    store: &RedbStore,
    tables: [TableName<'_>; TABLE_COUNT],
) -> [Vec<KeyValue>; TABLE_COUNT] {
    let reader = store.read().unwrap();
    tables.map(|table| reader.scan_from(table, &[], usize::MAX).unwrap())
}

/// Original key and value bytes of every stored table after the journal closes.
pub(crate) fn stored_rows(
    directory: &tempfile::TempDir,
) -> std::collections::BTreeMap<String, Vec<KeyValue>> {
    let store = RedbStore::open(&super::Project::store_path(directory)).unwrap();
    all_table_rows(&store)
}
