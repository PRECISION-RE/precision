//! Namespace fences: the raw rows of a namespace that a family keeps but no route reaches.
//!
//! A fence is written when the rows of one namespace are provably its own and provably damaged. The route of the
//! namespace is withdrawn and its rows stay in place byte for byte; the readers skip them, and the catalogue
//! accounting keeps counting them through the fence record.

use std::ops::{Bound, ControlFlow};

use precision_claims::NamespaceId;
use precision_store::{StoreRead, StoreWriter, VisitOutcome};

use crate::JournalError;
use crate::constants::STATE_TABLE;
use crate::derived::accounting::{add, row_bytes};
use crate::derived::storage::cursor::namespace_of_key;
use crate::derived::storage::editions::index_key::EditionIndexKey;
use crate::derived::storage::keys::NAMESPACE_KEY_LEN;
use crate::derived::storage::traversal;
use crate::derived::{DerivedError, FamilyTables};
use crate::schema::{FamilyGeneration, LayoutDirectoryError, NamespaceFence};

/// The parsed key in storage order, and its decoded fence.
pub(crate) type FenceRecord = ((NamespaceId, FamilyGeneration), NamespaceFence);

const FENCE_PREFIX: &[u8; NamespaceFence::PREFIX.len()] =
    NamespaceFence::PREFIX.first_chunk().unwrap();
const FENCE_PREFIX_END: [u8; FENCE_PREFIX.len()] = {
    let mut end = *FENCE_PREFIX;
    let [.., last] = &mut end;
    *last += 1;
    end
};

/// Every fence of the store, whatever the state of the family it names.
#[derive(Debug, Default)]
pub(crate) struct Fences<Rows = Vec<FenceRecord>> {
    records: Rows,
    record_bytes: u64,
}

/// The rows the fences of one family keep in its tables.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FencedRows {
    /// Bytes of the fenced header rows.
    pub(crate) header_bytes: u64,
    /// Fenced item rows.
    pub(crate) items: u64,
    /// Fenced owner index rows.
    pub(crate) owners: u64,
    /// Fenced element index rows.
    pub(crate) elements: u64,
}

/// What a row found in a family's table says about its namespace's route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowRoute {
    /// The namespace is routed to the family that holds the row.
    Routed,
    /// The row belongs to a namespace fenced in this family: readers skip it.
    Fenced,
}

impl Fences {
    /// Reads every fence record.
    ///
    /// # Errors
    ///
    /// [`JournalError::NamespaceFenceRefused`] for a record or a key that does not validate, and the store error of
    /// the scan.
    #[cfg(test)]
    pub(crate) fn read(reader: &(impl StoreRead + ?Sized)) -> Result<Self, JournalError> {
        let mut fences = Self::default();
        let completed = visit_fences(
            reader,
            &mut || Ok(ControlFlow::<std::convert::Infallible>::Continue(())),
            |record, bytes| {
                fences.record_bytes = add(fences.record_bytes, bytes)?;
                fences.records.push(record);
                Ok(ControlFlow::Continue(()))
            },
        )?;
        Ok(traversal::complete(completed.map_continue(|()| fences)))
    }

    /// Validates and measures each fence while leaving the rows in place.
    pub(crate) fn count_bytes_until(
        reader: &(impl StoreRead + ?Sized),
        checkpoint: &mut impl FnMut() -> Result<ControlFlow<()>, JournalError>,
    ) -> Result<ControlFlow<(), u64>, JournalError> {
        let mut total = 0;
        let walked = visit_fences(reader, checkpoint, |_, bytes| {
            total = add(total, bytes)?;
            Ok(ControlFlow::Continue(()))
        })?;
        Ok(walked.map_continue(|()| total))
    }
}

impl<Rows: AsRef<[FenceRecord]>> Fences<Rows> {
    /// The rows are already ordered by namespace digest and big-endian generation in the store.
    pub(super) const fn from_rows(records: Rows, record_bytes: u64) -> Self {
        Self {
            records,
            record_bytes,
        }
    }

    /// Whether `namespace` is fenced in the family of `generation`.
    pub(crate) fn contains(&self, generation: FamilyGeneration, namespace: NamespaceId) -> bool {
        self.contains_namespace_digest(generation, namespace.identity_ref().digest())
    }

    /// Checks fence membership directly against a borrowed namespace digest.
    pub(in crate::derived::storage) fn contains_namespace_digest(
        &self,
        generation: FamilyGeneration,
        digest: &[u8; NAMESPACE_KEY_LEN],
    ) -> bool {
        self.records
            .as_ref()
            .binary_search_by(|((namespace, family), _)| {
                namespace
                    .identity_ref()
                    .digest()
                    .cmp(digest)
                    .then_with(|| family.cmp(&generation))
            })
            .is_ok()
    }

    /// Whether the family contains any fenced namespace.
    pub(in crate::derived::storage) fn has_family_fences(
        &self,
        generation: FamilyGeneration,
    ) -> bool {
        self.records
            .as_ref()
            .iter()
            .any(|((_, family), _)| *family == generation)
    }

    /// The bytes every fence record holds in the catalogue accounting.
    pub(crate) const fn record_bytes(&self) -> u64 {
        self.record_bytes
    }

    /// The rows the fences of `generation` keep in its tables.
    ///
    /// # Errors
    ///
    /// [`DerivedError::AccountingOverflow`] when a sum does not fit.
    pub(crate) fn rows_of(&self, generation: FamilyGeneration) -> Result<FencedRows, DerivedError> {
        let mut rows = FencedRows::default();
        for fence in self
            .records
            .as_ref()
            .iter()
            .filter(|((_, fenced), _)| *fenced == generation)
            .map(|(_, fence)| fence)
        {
            rows.header_bytes = add(rows.header_bytes, fence.header_bytes())?;
            rows.items = add(rows.items, fence.items())?;
            rows.owners = add(rows.owners, fence.owners())?;
            rows.elements = add(rows.elements, fence.elements())?;
        }
        Ok(rows)
    }
}

pub(super) fn visit_fences<Stopped>(
    reader: &(impl StoreRead + ?Sized),
    checkpoint: &mut impl FnMut() -> Result<ControlFlow<Stopped>, JournalError>,
    mut visit: impl FnMut(FenceRecord, u64) -> Result<ControlFlow<Stopped>, JournalError>,
) -> Result<ControlFlow<Stopped>, JournalError> {
    traversal::visit_borrowed_prefix(reader, STATE_TABLE, FENCE_PREFIX, |key, value| {
        let checked = checkpoint()?;
        if checked.is_break() {
            return Ok(checked);
        }
        let refused = |source| JournalError::NamespaceFenceRefused { source };
        let (namespace_key, generation) = NamespaceFence::parts_of_key(key)
            .ok_or(refused(LayoutDirectoryError::Integrity { version: 1 }))?;
        let fence = NamespaceFence::decode(value, generation).map_err(refused)?;
        let record = ((namespace_of_key(namespace_key)?, generation), fence);
        visit(record, row_bytes(key, value))
    })
}

/// Checks for a physical fence before admitting an owned index on a stable view.
pub(super) fn has_fence_rows(reader: &(impl StoreRead + ?Sized)) -> Result<bool, JournalError> {
    let visited = reader.visit_range(
        STATE_TABLE,
        Bound::Included(FENCE_PREFIX),
        Bound::Excluded(&FENCE_PREFIX_END),
        &mut |_, _| ControlFlow::Break(()),
    )?;
    Ok(visited == VisitOutcome::Stopped)
}

/// Fences the rows of `namespace` in the family of `tables`, counting them first, and returns the bytes the record
/// adds. The route, the rows and the baseline are the caller's.
///
/// # Errors
///
/// The checked accounting refusals and the store errors of the scans and the write.
pub(crate) fn write_fence(
    writer: &mut impl StoreWriter,
    tables: &FamilyTables,
    namespace: NamespaceId,
    checkpoint: &mut impl FnMut() -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<(), u64>, JournalError> {
    let identity = namespace.identity();
    let namespace_key = identity.digest();
    let mut header_bytes = 0;
    let headers = traversal::visit_borrowed_prefix(
        writer,
        tables.namespaces()?,
        namespace_key,
        |key, value| {
            if checkpoint()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            header_bytes = add(header_bytes, row_bytes(key, value))?;
            Ok(ControlFlow::Continue(()))
        },
    )?;
    if headers.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let ControlFlow::Continue(items) =
        count_rows(writer, tables.items()?, namespace_key, checkpoint, |_| true)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let ControlFlow::Continue(owners) =
        count_rows(writer, tables.owners()?, &[], checkpoint, |key| {
            owner_namespace(key) == Some(namespace_key.as_slice())
        })?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let ControlFlow::Continue(elements) =
        count_rows(writer, tables.elements()?, &[], checkpoint, |key| {
            element_namespace(key) == Some(namespace_key.as_slice())
        })?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let fence = NamespaceFence::of(tables.generation(), header_bytes, items, owners, elements);
    let key = NamespaceFence::key_array(namespace_key, tables.generation());
    let value = fence.encode();
    if checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    writer.put(STATE_TABLE, &key, &value)?;
    Ok(ControlFlow::Continue(row_bytes(&key, &value)))
}

fn count_rows<const N: usize>(
    reader: &impl StoreRead,
    table: precision_store::TableName<'_>,
    prefix: &[u8; N],
    checkpoint: &mut impl FnMut() -> Result<ControlFlow<()>, JournalError>,
    matches: impl Fn(&[u8]) -> bool,
) -> Result<ControlFlow<(), u64>, JournalError> {
    let mut rows: u64 = 0;
    let walked = traversal::visit_borrowed_prefix(reader, table, prefix, |key, _| {
        if checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if matches(key) {
            rows = add(rows, 1)?;
        }
        Ok(ControlFlow::Continue(()))
    })?;
    Ok(walked.map_continue(|()| rows))
}

/// Whether `namespace` is fenced in the family of `generation`, read from the store.
///
/// # Errors
///
/// The store error of the read.
pub(crate) fn is_fenced(
    reader: &(impl StoreRead + ?Sized),
    namespace: NamespaceId,
    generation: FamilyGeneration,
) -> Result<bool, JournalError> {
    let key = NamespaceFence::key_array(namespace.identity().digest(), generation);
    let mut found = false;
    reader.visit(STATE_TABLE, &key, &mut |_, _| {
        found = true;
        std::ops::ControlFlow::Break(())
    })?;
    Ok(found)
}

/// Logical namespace bytes of a complete immutable owner-index key.
pub(crate) fn owner_namespace(key: &[u8]) -> Option<&[u8]> {
    EditionIndexKey::owner_namespace_key(key).ok()
}

/// Logical namespace bytes of a complete immutable element-index key.
pub(crate) fn element_namespace(key: &[u8]) -> Option<&[u8]> {
    EditionIndexKey::element_namespace_key(key).ok()
}

#[cfg(test)]
mod tests;
