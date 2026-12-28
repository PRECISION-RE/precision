//! Read-time value substitution for every existing row of one selected table.

mod tests;

use std::ops::{Bound, ControlFlow};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use precision_store::{
    EntryVisitor, KeyValue, OpenError, Store, StoreError, StoreRead, TableInspection,
    TableMetadataVisitor, TableName, VisitOutcome,
};
use precision_store_redb::{RedbReader, RedbStore, RedbWriter};

/// The selected table and its shared replacement value.
type TableReplacement = Option<(String, Arc<[u8]>)>;

/// The row to answer, and whether to answer it yet.
#[derive(Clone)]
pub(super) struct Tamper {
    armed: Arc<AtomicBool>,
    table_replacement: Arc<std::sync::Mutex<TableReplacement>>,
}

impl Tamper {
    /// Substitutes `value` on every read of an existing row in `table`.
    pub(super) fn arm(&self, table: &str, value: Vec<u8>) {
        *self.table_replacement.lock().unwrap() = Some((table.to_owned(), value.into()));
        self.armed.store(true, Ordering::SeqCst);
    }

    fn value_for(&self, table: TableName<'_>) -> Option<Arc<[u8]>> {
        if self.armed.load(Ordering::SeqCst)
            && let Some((name, value)) = &*self.table_replacement.lock().unwrap()
            && name == table.as_str()
        {
            Some(Arc::clone(value))
        } else {
            None
        }
    }

    fn visit_value(
        &self,
        table: TableName<'_>,
        key: &[u8],
        value: &[u8],
        visitor: &mut EntryVisitor<'_>,
    ) -> ControlFlow<()> {
        let replacement = self.value_for(table);
        visitor(key, replacement.as_deref().unwrap_or(value))
    }

    fn replace_entry(&self, table: TableName<'_>, entry: KeyValue) -> KeyValue {
        match self.value_for(table) {
            Some(value) => {
                let (key, _) = entry.into_parts();
                KeyValue::new(key, value.to_vec())
            }
            None => entry,
        }
    }
}

/// A redb store whose readers can be made to answer a damaged row.
pub(super) struct TamperingStore {
    inner: RedbStore,
    pub(super) tamper: Tamper,
}

/// Reader of a [`TamperingStore`].
pub(super) struct TamperingReader {
    inner: RedbReader,
    tamper: Tamper,
}

impl Store for TamperingStore {
    type Reader = TamperingReader;
    type Writer = RedbWriter;

    fn open(path: &Path) -> Result<Self, OpenError> {
        Ok(Self {
            inner: RedbStore::open(path)?,
            tamper: Tamper {
                armed: Arc::default(),
                table_replacement: Arc::default(),
            },
        })
    }

    fn read(&self) -> Result<Self::Reader, StoreError> {
        Ok(TamperingReader {
            inner: self.inner.read()?,
            tamper: self.tamper.clone(),
        })
    }

    fn write(&self) -> Result<Self::Writer, StoreError> {
        self.inner.write()
    }
}

impl StoreRead for TamperingReader {
    fn visit_table_metadata(
        &self,
        visitor: &mut TableMetadataVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        self.inner.visit_table_metadata(visitor)
    }

    fn visit(
        &self,
        table: TableName<'_>,
        key: &[u8],
        visitor: &mut EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        self.inner.visit(table, key, &mut |key, value| {
            self.tamper.visit_value(table, key, value, visitor)
        })
    }

    fn visit_range(
        &self,
        table: TableName<'_>,
        start: Bound<&[u8]>,
        end: Bound<&[u8]>,
        visitor: &mut EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        self.inner
            .visit_range(table, start, end, &mut |key, value| {
                self.tamper.visit_value(table, key, value, visitor)
            })
    }

    fn visit_last(
        &self,
        table: TableName<'_>,
        visitor: &mut EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        self.inner.visit_last(table, &mut |key, value| {
            self.tamper.visit_value(table, key, value, visitor)
        })
    }

    fn get(&self, table: TableName<'_>, key: &[u8]) -> Result<Option<Vec<u8>>, StoreError> {
        let found = self.inner.get(table, key)?;
        if found.is_some()
            && let Some(value) = self.tamper.value_for(table)
        {
            return Ok(Some(value.to_vec()));
        }
        Ok(found)
    }

    fn scan_from(
        &self,
        table: TableName<'_>,
        start: &[u8],
        limit: usize,
    ) -> Result<Vec<KeyValue>, StoreError> {
        Ok(self
            .inner
            .scan_from(table, start, limit)?
            .into_iter()
            .map(|entry| self.tamper.replace_entry(table, entry))
            .collect())
    }

    fn scan_range(
        &self,
        table: TableName<'_>,
        start: &[u8],
        end: &[u8],
        limit: usize,
    ) -> Result<Vec<KeyValue>, StoreError> {
        Ok(self
            .inner
            .scan_range(table, start, end, limit)?
            .into_iter()
            .map(|entry| self.tamper.replace_entry(table, entry))
            .collect())
    }

    fn last(&self, table: TableName<'_>) -> Result<Option<KeyValue>, StoreError> {
        Ok(self
            .inner
            .last(table)?
            .map(|entry| self.tamper.replace_entry(table, entry)))
    }

    fn inspect_table(&self, table: TableName<'_>) -> Result<TableInspection, StoreError> {
        self.inner.inspect_table(table)
    }
}
