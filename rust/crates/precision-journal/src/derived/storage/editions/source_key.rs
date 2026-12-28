#[cfg(test)]
use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};

use super::super::keys::NAMESPACE_KEY_LEN;
use super::location::EDITION_KEY_BYTES;
use super::location::EditionKeyError;
use crate::DerivedError;
use crate::derived::storage::stored_row::row_failure;

mod edition;
pub(super) use edition::EditionSourceKey;

/// Logical namespace of an exact control key or complete immutable production key.
pub(in crate::derived::storage) fn namespace_of_source_key(
    key: &[u8],
) -> Result<precision_claims::NamespaceId, DerivedError> {
    let namespace = match key.len() {
        NAMESPACE_KEY_LEN | EDITION_KEY_BYTES => key.get(..NAMESPACE_KEY_LEN).unwrap_or(key),
        actual => {
            return Err(row_failure(EditionKeyError::Length {
                actual,
                expected: EDITION_KEY_BYTES,
            }));
        }
    };
    super::super::cursor::namespace_of_key(namespace)
}

/// Fixed original control or production key retaining only its live continuation storage.
#[cfg(test)]
#[derive(Debug)]
pub(super) struct ReservedSourceKey<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    bytes: [u8; EDITION_KEY_BYTES],
    length: usize,
    _reservation: MemoryReservation<'memory, 'resources, A>,
}

#[cfg(test)]
impl<'memory, 'resources, A> ReservedSourceKey<'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    /// Admits and copies an exact logical-control or immutable-production key.
    ///
    /// # Errors
    /// Original key width or cumulative admission refusal.
    pub(super) fn new(
        key: &[u8],
        memory: &'memory ScopedMemory<'resources, A>,
    ) -> Result<Self, DerivedError> {
        if key.len() != NAMESPACE_KEY_LEN && key.len() != EDITION_KEY_BYTES {
            return Err(row_failure(SourceKeyError::Length { actual: key.len() }));
        }
        let reservation = memory
            .reserve(size_of::<Self>() as u64)
            .map_err(Into::into)?;
        let mut prepared = Self {
            bytes: [0; EDITION_KEY_BYTES],
            length: key.len(),
            _reservation: reservation,
        };
        prepared.bytes[..key.len()].copy_from_slice(key);
        Ok(prepared)
    }
}

#[cfg(test)]
impl<A: ResourceAdmission + ?Sized> ReservedSourceKey<'_, '_, A> {
    pub(super) fn as_slice(&self) -> &[u8] {
        &self.bytes[..self.length]
    }
}

/// A source-partition key identifies neither a logical control nor a complete immutable production.
#[cfg(test)]
#[derive(Debug, thiserror::Error)]
pub(super) enum SourceKeyError {
    #[error(
        "source row key has {actual} bytes; expected {NAMESPACE_KEY_LEN} or {EDITION_KEY_BYTES}"
    )]
    Length { actual: usize },
}
