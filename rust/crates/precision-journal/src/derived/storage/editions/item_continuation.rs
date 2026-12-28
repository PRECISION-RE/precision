use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};

use super::item_key::{EditionItemKeyBytes, EditionItemKeyError, MAX_ITEM_KEY_BYTES};
use super::location::{EDITION_KEY_BYTES, EditionLocation};
use crate::DerivedError;
use crate::derived::storage::RowKind;
use crate::derived::storage::stored_row::row_failure;

/// A fixed physical continuation retaining only its live key storage.
pub(super) struct ReservedItemKey<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    key: EditionItemKeyBytes,
    _reservation: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A> ReservedItemKey<'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    /// Constructs an exact source-bound key after admitting result and temporary storage.
    ///
    /// # Errors
    /// Original suffix or cumulative admission refusal.
    pub(super) fn new(
        source: EditionLocation,
        kind: RowKind,
        suffix: &[u8],
        memory: &'memory ScopedMemory<'resources, A>,
    ) -> Result<Self, DerivedError> {
        let reservation = memory
            .reserve(size_of::<Self>() as u64)
            .map_err(Into::into)?;
        let transient = memory
            .reserve(
                (size_of::<[u8; EDITION_KEY_BYTES]>()
                    + size_of::<Result<EditionItemKeyBytes, EditionItemKeyError>>())
                    as u64,
            )
            .map_err(Into::into)?;
        let key = EditionItemKeyBytes::new(source, kind, suffix).map_err(row_failure)?;
        let prepared = Self {
            key,
            _reservation: reservation,
        };
        drop(transient);
        Ok(prepared)
    }

    /// Transfers a verified full-width item key into owned continuation storage.
    pub(super) fn copy_full_key(
        key: &[u8; MAX_ITEM_KEY_BYTES],
        memory: &'memory ScopedMemory<'resources, A>,
    ) -> Result<Self, DerivedError> {
        let reservation = memory
            .reserve(size_of::<Self>() as u64)
            .map_err(Into::into)?;
        Ok(Self {
            key: EditionItemKeyBytes::copy_full_key(key),
            _reservation: reservation,
        })
    }
}

impl<A: ResourceAdmission + ?Sized> ReservedItemKey<'_, '_, A> {
    /// Original physical bytes while their reservation remains live.
    pub(super) fn as_slice(&self) -> &[u8] {
        self.key.as_slice()
    }
}
