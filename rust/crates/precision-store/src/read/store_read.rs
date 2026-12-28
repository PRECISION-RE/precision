use super::{PrefixSuccessorQuery, SnapshotRanges, TableInspection, VisitOutcome};
use crate::entry::KeyValue;
use crate::error::StoreError;
use crate::table::TableName;
use std::ops::Bound;

/// Snapshot reads or the writer's current staged view, without creating tables.
///
/// Writer contention or reentry returns [`StoreError::Busy`].
/// Callback unwind permanently refuses the writer through [`StoreError::TransactionLockPoisoned`].
pub trait StoreRead {
    /// An optional identity shared by readers of one unchanged committed state.
    ///
    /// Equal identities guarantee identical table names, keys and values, including across reads.
    /// A staged view, an adapter that can substitute rows, or a store without this guarantee returns
    /// `None`. Stability within a single reader is insufficient.
    fn committed_snapshot(&self) -> Option<&crate::CommittedSnapshot> {
        None
    }

    /// Whether repeated successful reads see the same keys and bytes throughout a shared borrow.
    ///
    /// A snapshot or a writer that requires exclusive access to change its staged rows can
    /// guarantee this. A wrapper that can substitute rows independently uses the default.
    fn has_stable_read_view(&self) -> bool {
        false
    }

    /// Pull-based ranges for readers that can keep serving the same snapshot
    /// while a range and its current row are live.
    fn snapshot_ranges(&self) -> Option<&dyn SnapshotRanges> {
        None
    }

    /// Forward prefix lookups that release the resume borrow before delivery.
    fn supports_prefix_successors(&self) -> bool {
        false
    }

    /// Visits the first key after the supplied resume key within `prefix`.
    ///
    /// Starts inclusively at the prefix when the query has no resume key.
    /// A resume key is exclusive. The seek releases the previous key
    /// before delivery so the query can replace its backing.
    /// Missing tables, empty ranges and a next key outside the prefix exhaust.
    /// Reports Stopped after the single delivery. None means this reader
    /// lacks prefix seeks, before observing a row or invoking the query.
    ///
    /// # Errors
    /// Original read failure, which takes precedence over a provisional row.
    fn visit_prefix_successor(
        &self,
        _table: TableName<'_>,
        _prefix: &[u8],
        _query: &mut dyn PrefixSuccessorQuery,
    ) -> Option<Result<VisitOutcome, StoreError>> {
        None
    }

    /// Exact value visits whose backend checks finish before the value is delivered.
    fn snapshot_values(&self) -> Option<&dyn SnapshotValues> {
        None
    }

    /// Exact value reads whose temporary keys expire before delivery.
    ///
    /// A writer can offer this operation while holding its transaction
    /// entrance during delivery. Use the snapshot capability for nested reads.
    fn exact_value_reads(&self) -> Option<&dyn SnapshotValues> {
        self.snapshot_values()
    }

    /// Visits raw metadata in engine order without collecting names or creating table handles.
    ///
    /// The visitor admits raw lengths before validation and stops before decoding the next entry.
    /// Retained names require caller admission and an owned copy within the callback.
    ///
    /// ```compile_fail,E0521
    /// use precision_store::StoreRead;
    /// fn leak(reader: &dyn StoreRead) -> Option<&str> {
    ///     let mut escaped = None;
    ///     reader.visit_table_metadata(&mut |raw| {
    ///         escaped = Some(raw.validate().unwrap().name.as_str());
    ///         std::ops::ControlFlow::Continue(())
    ///     }).unwrap();
    ///     escaped
    /// }
    /// ```
    /// Writer callbacks hold the exclusive transaction entrance; nested access returns Busy.
    ///
    /// # Errors
    /// Returns a typed transaction entrance failure or a source-preserving engine failure.
    fn visit_table_metadata(
        &self,
        visitor: &mut super::TableMetadataVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError>;
    /// Borrows one entry while its backend guard lives, without an owned key/value copy.
    ///
    /// The callback may inspect lengths and admit selected copies before retaining them.
    /// Caller-owned typed errors remain outside the backend error channel.
    /// Reading never creates a table or stages an untouched existing table.
    ///
    /// # Errors
    /// [`StoreError::Backend`] when the engine fails before visitation completes.
    fn visit(
        &self,
        table: TableName<'_>,
        key: &[u8],
        visitor: &mut super::EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError>;

    /// Ordered borrowed entries within `start` and `end`, stopping immediately at the visitor's break.
    ///
    /// Empty ranges and missing tables exhaust without visiting an entry.
    /// Resume after an admitted copied key with `Bound::Excluded`; no unrelated row is copied.
    /// References and backend guards cannot escape the callback or outlive this call.
    ///
    /// ```compile_fail,E0521
    /// use precision_store::{StoreRead, TableName};
    /// use std::ops::Bound;
    /// fn leak(reader: &dyn StoreRead) -> Option<&[u8]> {
    ///     let mut escaped = None;
    ///     reader.visit_range(TableName::new("rows").unwrap(), Bound::Unbounded, Bound::Unbounded,
    ///         &mut |_, value| { escaped = Some(value); std::ops::ControlFlow::Continue(()) }).unwrap();
    ///     escaped
    /// }
    /// ```
    ///
    /// # Errors
    /// [`StoreError::Backend`] when the engine fails before visitation completes.
    fn visit_range(
        &self,
        table: TableName<'_>,
        start: Bound<&[u8]>,
        end: Bound<&[u8]>,
        visitor: &mut super::EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError>;

    /// Borrows the greatest-key entry, or returns `VisitOutcome::Absent` without invoking the visitor.
    ///
    /// # Errors
    /// [`StoreError::Backend`] when the engine fails before visitation completes.
    fn visit_last(
        &self,
        table: TableName<'_>,
        visitor: &mut super::EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError>;

    /// The value under `key` in `table`, `None` when there is none or the table does not exist.
    ///
    /// # Errors
    ///
    /// [`StoreError::Backend`] when the engine fails.
    fn get(&self, table: TableName<'_>, key: &[u8]) -> Result<Option<Vec<u8>>, StoreError>;

    /// Up to `limit` entries of `table` whose key is `start` or greater, in key order.
    ///
    /// # Errors
    ///
    /// [`StoreError::Backend`] when the engine fails.
    fn scan_from(
        &self,
        table: TableName<'_>,
        start: &[u8],
        limit: usize,
    ) -> Result<Vec<KeyValue>, StoreError>;

    /// Up to `limit` entries of `table` whose key is `start` or greater and less than `end`, in key order.
    ///
    /// # Errors
    ///
    /// [`StoreError::Backend`] when the engine fails.
    fn scan_range(
        &self,
        table: TableName<'_>,
        start: &[u8],
        end: &[u8],
        limit: usize,
    ) -> Result<Vec<KeyValue>, StoreError>;

    /// The entry of `table` with the greatest key, `None` when the table is empty or does not exist.
    ///
    /// # Errors
    ///
    /// [`StoreError::Backend`] when the engine fails.
    fn last(&self, table: TableName<'_>) -> Result<Option<KeyValue>, StoreError>;

    /// The actual state of `table` as this view sees it, without creating or staging anything.
    ///
    /// A writer sees its own staged creations and deletions; a missing table stays missing in the writer
    /// and in the committed store alike. A table of the name with another kind or other key and value types
    /// is [`TableInspection::Mismatched`], never skipped.
    ///
    /// # Errors
    ///
    /// [`StoreError::Backend`] when the engine fails.
    fn inspect_table(&self, table: TableName<'_>) -> Result<TableInspection, StoreError>;
}

/// Supplies a lookup key under the caller's original scope.
pub type SnapshotKeySource<'call> = dyn FnMut(&mut dyn FnMut(&[u8])) + 'call;

/// One lookup that supplies a key and receives its exact stored entry.
pub trait SnapshotEntryQuery {
    /// Supplies a key under the query's existing admission.
    fn with_key(&mut self, lookup: &mut dyn FnMut(&[u8]));

    /// Receives the original key and value after the supplied key retires.
    fn found(&mut self, key: &[u8], value: &[u8]);
}

/// Exact borrowed keys and values from a stable read view.
pub trait SnapshotEntries {
    /// Validates the first supplied key during lookup. The visitor receives
    /// the identical stored key and its value at most once after the key
    /// supplier returns.
    /// Missing tables, keys, or offers succeed without delivery.
    ///
    /// # Errors
    /// The original backend error. Errors precede delivery of the entry.
    fn visit_entry_with_key(
        &self,
        table: TableName<'_>,
        query: &mut dyn SnapshotEntryQuery,
    ) -> Result<(), StoreError>;
}

/// Exact borrowed values from a stable read view.
pub trait SnapshotValues {
    /// Offers original stored keys when the provider can lend both parts of
    /// an exact entry after retiring the lookup key.
    fn entries(&self) -> Option<&dyn SnapshotEntries> {
        None
    }

    /// Delivers the value for the exact key at most once. A missing table or
    /// key succeeds without invoking the visitor. The borrow ends with the visit.
    ///
    /// # Errors
    /// The original backend error opening the table or looking up the key.
    /// Every backend error precedes the visitor. Once called, it is followed
    /// by a successful return.
    fn visit_value(
        &self,
        table: TableName<'_>,
        key: &[u8],
        visitor: &mut dyn FnMut(&[u8]),
    ) -> Result<(), StoreError> {
        self.visit_value_with_key(table, &mut |lookup| lookup(key), visitor)
    }

    /// Looks up the first offered key, then delivers the value after the
    /// key source returns. This permits a temporary key to expire first.
    ///
    /// A missing table, key or offered key succeeds without a visit.
    /// Every backend error precedes delivery of the value.
    ///
    /// # Errors
    /// Original backend error opening the table or looking up the first key.
    fn visit_value_with_key(
        &self,
        table: TableName<'_>,
        keys: &mut SnapshotKeySource<'_>,
        visitor: &mut dyn FnMut(&[u8]),
    ) -> Result<(), StoreError>;
}
