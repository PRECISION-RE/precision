use std::ops::Bound;

use crate::{StoreError, TableName};

/// Borrowed fields from one exact physical row of an ordered range.
#[derive(Debug)]
pub struct SnapshotRowShape<'row> {
    /// Key as stored in the snapshot.
    pub key: &'row [u8],
    /// Length of the corresponding stored value.
    pub value_len: usize,
    /// This and the preceding key share the complete requested group prefix.
    pub continued_group: bool,
}

/// A snapshot cursor that borrows a row's key and reports its value length.
///
/// The next step releases the previous row. Dropping the cursor does not
/// step to another row, and the owning snapshot remains available for reads.
pub trait SnapshotRange {
    /// Advances once and returns the original key while its row is borrowed.
    ///
    /// # Errors
    /// The original backend error for this step.
    fn next_key(&mut self) -> Result<Option<&[u8]>, StoreError> {
        Ok(self.next_grouped_key(0)?.map(|(key, _)| key))
    }

    /// Whether key-only steps can retire the value information inside the backend.
    fn has_compact_grouped_keys(&self) -> bool {
        false
    }

    /// Advances once and returns the original key and its group relation.
    ///
    /// A short key starts a new group, just as it does for `next_shape`.
    ///
    /// # Errors
    /// The original backend error for this step.
    fn next_grouped_key(
        &mut self,
        group_prefix_len: usize,
    ) -> Result<Option<(&[u8], bool)>, StoreError> {
        Ok(self
            .next_shape(group_prefix_len)?
            .map(|row| (row.key, row.continued_group)))
    }

    /// Advances once and compares the first `group_prefix_len` bytes of this
    /// key and the preceding key. A missing or short key starts a new group.
    ///
    /// # Errors
    /// The original backend error for this step.
    fn next_shape(
        &mut self,
        group_prefix_len: usize,
    ) -> Result<Option<SnapshotRowShape<'_>>, StoreError>;
}

/// Ordered range cursors from a stable, reentrant snapshot.
pub trait SnapshotRanges {
    /// Opens a range over the exact bounds. A missing table has no cursor.
    ///
    /// # Errors
    /// An error opening the original table or initializing its range.
    fn range_shapes(
        &self,
        table: TableName<'_>,
        start: Bound<&[u8]>,
        end: Bound<&[u8]>,
    ) -> Result<Option<Box<dyn SnapshotRange + '_>>, StoreError>;
}
