use std::ops::ControlFlow;

use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use precision_store::StoreWriter;

use super::{ReleaseError, RemovedRows};
use crate::JournalError;
use crate::derived::accounting::{add, row_bytes};
use crate::derived::storage::editions::claim_source::open_validated_claim;
use crate::derived::storage::editions::index_key_bytes::ReservedIndexKey;
use crate::derived::storage::editions::item_continuation::ReservedItemKey;
use crate::derived::storage::editions::item_key::EditionItemKey;
use crate::derived::storage::editions::location::EditionLocation;
use crate::derived::storage::stored_row::row_failure;
use crate::derived::{DerivedError, FamilyTables};

/// One borrowed row's exact admitted deletion keys, with no retained payload value.
#[derive(bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub(super) struct PreparedRowRemoval<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    key: ReservedItemKey<'memory, 'resources, A>,
    indexes: Option<(
        ReservedIndexKey<'memory, 'resources, A>,
        ReservedIndexKey<'memory, 'resources, A>,
    )>,
    bytes: u64,
    _reservation: MemoryReservation<'memory, 'resources, A>,
}

#[cfg(test)]
mod tests;

impl<'memory, 'resources, A> PreparedRowRemoval<'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    /// Admits the item key and both exact claim-index keys before their backend borrow ends.
    pub(super) fn prepare(
        key: &[u8],
        value: &[u8],
        location: EditionLocation,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), Self>, JournalError> {
        let reservation = memory
            .reserve(size_of::<Self>() as u64)
            .map_err(Into::<DerivedError>::into)?;
        let parsed = EditionItemKey::read(key, location).map_err(row_failure)?;
        let stored = ReservedItemKey::new(location, parsed.kind(), parsed.suffix(), memory)?;
        let indexes = if parsed.kind() == crate::derived::storage::RowKind::Claim {
            let ControlFlow::Continue(claim) =
                open_validated_claim(value, None, memory, checkpoint)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            let ControlFlow::Continue(id) = claim.id()? else {
                return Ok(ControlFlow::Break(()));
            };
            let ControlFlow::Continue(element) = claim.stored_element()? else {
                return Ok(ControlFlow::Break(()));
            };
            if id.digest().as_slice() != parsed.suffix() {
                return Err(DerivedError::RowKeyMismatch {
                    namespace: location.namespace,
                }
                .into());
            }
            let owner = ReservedIndexKey::owner(location, id, memory)?;
            let element = ReservedIndexKey::element_from_stored(location, id, element, memory)?;
            Some((owner, element))
        } else {
            None
        };
        Ok(ControlFlow::Continue(
            Self::builder()
                .key(stored)
                .maybe_indexes(indexes)
                .bytes(row_bytes(key, value))
                .reservation(reservation)
                .build(),
        ))
    }

    /// Removes only this item and its independently verified empty index rows.
    pub(super) fn delete(
        self,
        writer: &mut impl StoreWriter,
        tables: &FamilyTables,
    ) -> Result<RemovedRows, ReleaseError> {
        writer
            .delete(
                tables.items().map_err(JournalError::from)?,
                self.key.as_slice(),
            )
            .map_err(JournalError::from)?;
        let mut removed = RemovedRows {
            deleted: 1,
            removed: self.bytes,
        };
        if let Some((owner, element)) = self.indexes {
            for (table, key) in [
                (
                    tables.owners().map_err(JournalError::from)?,
                    owner.as_slice(),
                ),
                (
                    tables.elements().map_err(JournalError::from)?,
                    element.as_slice(),
                ),
            ] {
                writer.delete(table, key).map_err(JournalError::from)?;
                removed.deleted = add(removed.deleted, 1).map_err(JournalError::from)?;
                removed.removed =
                    add(removed.removed, key.len() as u64).map_err(JournalError::from)?;
            }
        }
        Ok(removed)
    }
}
