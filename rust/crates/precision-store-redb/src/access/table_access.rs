use precision_store::{KeyValue, StoreError, TableName};
use redb::{MultimapTableDefinition, ReadableTable, TableDefinition};

use super::byte_table::Bytes;
use super::error_mapping::backend;
use super::owned_copy::copy_bytes;

/// Definition of the table called `table`.
pub(crate) const fn definition(table: TableName<'_>) -> TableDefinition<'_, Bytes, Bytes> {
    TableDefinition::new(table.as_str())
}

/// Definition of the multimap table called `table`, which only a deletion names: the store keeps no such table.
pub(crate) const fn multimap_definition(
    table: TableName<'_>,
) -> MultimapTableDefinition<'_, Bytes, Bytes> {
    MultimapTableDefinition::new(table.as_str())
}

/// The value under `key` in `opened`.
pub(crate) fn get_in(
    opened: &impl ReadableTable<Bytes, Bytes>,
    key: &[u8],
) -> Result<Option<Vec<u8>>, StoreError> {
    let found = opened.get(key).map_err(backend)?;
    Ok(found.map(|guard| copy_bytes(guard.value())))
}

/// Up to `limit` entries of `opened` from `start` on.
pub(crate) fn scan_in(
    opened: &impl ReadableTable<Bytes, Bytes>,
    start: &[u8],
    limit: usize,
) -> Result<Vec<KeyValue>, StoreError> {
    collect_entries(opened.range::<&[u8]>(start..).map_err(backend)?, limit)
}

/// Up to `limit` entries of `opened` from `start` up to, excluding, `end`.
pub(crate) fn range_in(
    opened: &impl ReadableTable<Bytes, Bytes>,
    start: &[u8],
    end: &[u8],
    limit: usize,
) -> Result<Vec<KeyValue>, StoreError> {
    collect_entries(opened.range::<&[u8]>(start..end).map_err(backend)?, limit)
}

/// The first `limit` entries of `entries`, copied out of the engine's guards.
fn collect_entries<'a>(
    entries: impl Iterator<
        Item = Result<
            (redb::AccessGuard<'a, Bytes>, redb::AccessGuard<'a, Bytes>),
            redb::StorageError,
        >,
    >,
    limit: usize,
) -> Result<Vec<KeyValue>, StoreError> {
    let mut collected = Vec::new();
    for entry in entries.take(limit) {
        let (key, value) = entry.map_err(backend)?;
        collected.push(KeyValue::new(
            copy_bytes(key.value()),
            copy_bytes(value.value()),
        ));
    }
    Ok(collected)
}

/// The entry of `opened` with the greatest key.
pub(crate) fn last_in(
    opened: &impl ReadableTable<Bytes, Bytes>,
) -> Result<Option<KeyValue>, StoreError> {
    let found = opened.last().map_err(backend)?;
    Ok(found.map(|(key, value)| KeyValue::new(copy_bytes(key.value()), copy_bytes(value.value()))))
}
