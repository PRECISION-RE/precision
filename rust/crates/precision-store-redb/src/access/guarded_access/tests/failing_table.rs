use crate::access::byte_table::Bytes;
use redb::{AccessGuard, Range, ReadableTable, ReadableTableMetadata, StorageError, TableStats};
use std::{borrow::Borrow, ops::RangeBounds};

pub(super) struct FailingTable;

fn failure() -> StorageError {
    StorageError::Io(std::io::Error::from(std::io::ErrorKind::Interrupted))
}

impl ReadableTableMetadata for FailingTable {
    fn stats(&self) -> Result<TableStats, StorageError> {
        Err(failure())
    }
    fn len(&self) -> Result<u64, StorageError> {
        Err(failure())
    }
}

impl ReadableTable<Bytes, Bytes> for FailingTable {
    fn get<'a>(
        &self,
        _key: impl Borrow<&'a [u8]>,
    ) -> Result<Option<AccessGuard<'_, Bytes>>, StorageError> {
        Err(failure())
    }
    fn range<'a, K>(
        &self,
        _range: impl RangeBounds<K> + 'a,
    ) -> Result<Range<'_, Bytes, Bytes>, StorageError>
    where
        K: Borrow<&'a [u8]> + 'a,
    {
        Err(failure())
    }
    fn first(
        &self,
    ) -> Result<Option<(AccessGuard<'_, Bytes>, AccessGuard<'_, Bytes>)>, StorageError> {
        Err(failure())
    }
    fn last(
        &self,
    ) -> Result<Option<(AccessGuard<'_, Bytes>, AccessGuard<'_, Bytes>)>, StorageError> {
        Err(failure())
    }
}
