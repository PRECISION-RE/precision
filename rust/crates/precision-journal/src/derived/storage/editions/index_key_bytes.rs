use precision_claims::{ClaimId, Element};
use precision_project_format::{
    CountSink, EmissionError, EmissionMode, SliceSink, SliceSinkError, emit_scoped,
};
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use zerocopy::IntoBytes;

use super::index_key::{ELEMENT_LENGTH_BYTES, EditionIndexKeyError, element_shape};
use super::location::{EDITION_KEY_BYTES, EditionLocation};
use super::source_key::EditionSourceKey;
use crate::derived::DerivedError;
use crate::derived::accounting::add;
use crate::derived::storage::keys::NAMESPACE_KEY_LEN;
use crate::derived::storage::stored_row::row_failure;

#[derive(Debug)]
enum IndexKeyBytes {
    Owner(OwnerIndexKeyBytes),
    Element { bytes: Vec<u8>, element_end: usize },
}

#[repr(C)]
#[derive(Debug, IntoBytes, zerocopy::Immutable)]
struct OwnerIndexKeyBytes {
    claim: [u8; NAMESPACE_KEY_LEN],
    source: [u8; EDITION_KEY_BYTES],
}

/// A complete physical lookup key retaining its actual storage admission.
#[derive(Debug)]
pub(crate) struct ReservedIndexKey<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    bytes: IndexKeyBytes,
    _reservation: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A> ReservedIndexKey<'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    /// Builds an owner lookup without allocating key storage.
    ///
    /// # Errors
    /// Original admission refusal before constructing the key.
    pub(crate) fn owner(
        source: EditionLocation,
        claim: ClaimId,
        memory: &'memory ScopedMemory<'resources, A>,
    ) -> Result<Self, DerivedError> {
        Self::owner_digest(EditionSourceKey::Location(&source), claim.digest(), memory)
    }

    /// Builds an owner key directly from the original checked item suffix.
    pub(super) fn owner_digest(
        source: EditionSourceKey<'_>,
        claim: &[u8; NAMESPACE_KEY_LEN],
        memory: &'memory ScopedMemory<'resources, A>,
    ) -> Result<Self, DerivedError> {
        let reservation = memory
            .reserve(size_of::<Self>() as u64)
            .map_err(Into::<DerivedError>::into)?;
        let mut bytes = OwnerIndexKeyBytes {
            claim: *claim,
            source: [0; EDITION_KEY_BYTES],
        };
        source.write_key(&mut bytes.source);
        let key = Self {
            bytes: IndexKeyBytes::Owner(bytes),
            _reservation: reservation,
        };
        Ok(key)
    }

    /// Emits the element directly into its single admitted physical key buffer.
    ///
    /// # Errors
    /// Original admission, element emission or key-length representation refusal.
    pub(crate) fn element(
        source: EditionLocation,
        claim: ClaimId,
        element: &Element,
        memory: &'memory ScopedMemory<'resources, A>,
    ) -> Result<Self, DerivedError> {
        Self::element_digest(
            EditionSourceKey::Location(&source),
            claim.digest(),
            element,
            memory,
        )
    }

    /// Emits the element and original checked suffix into one physical key.
    pub(super) fn element_digest(
        source: EditionSourceKey<'_>,
        claim: &[u8; NAMESPACE_KEY_LEN],
        element: &Element,
        memory: &'memory ScopedMemory<'resources, A>,
    ) -> Result<Self, DerivedError> {
        let temporary_bytes = (size_of::<CountSink>()
            + size_of::<SliceSink<'_>>()
            + size_of::<Result<(), EmissionError>>()
            + size_of::<Result<(), SliceSinkError>>()
            + size_of::<&Element>()
            + size_of::<MemoryReservation<'_, '_, A>>()) as u64;
        let temporary = memory
            .reserve(temporary_bytes)
            .map_err(Into::<DerivedError>::into)?;
        let mut count = CountSink::default();
        emit_scoped(element, EmissionMode::Identity, &mut count)?;
        let key = Self::write_element(source, claim, count.count(), memory, |bytes| {
            let mut sink = SliceSink::new(bytes);
            match emit_scoped(element, EmissionMode::Identity, &mut sink) {
                Ok(()) => sink.finish().map_err(row_failure),
                Err(EmissionError::Sink) => Err(match sink.finish() {
                    Err(cause) => row_failure(cause),
                    Ok(()) => EmissionError::Sink.into(),
                }),
                Err(cause) => Err(cause.into()),
            }
        })?;
        drop(temporary);
        Ok(key)
    }

    /// Copies the Element bytes of a Claim already verified in this store view.
    pub(super) fn element_from_stored(
        source: EditionLocation,
        claim: ClaimId,
        element: &[u8],
        memory: &'memory ScopedMemory<'resources, A>,
    ) -> Result<Self, DerivedError> {
        Self::element_from_stored_digest(
            EditionSourceKey::Location(&source),
            claim.digest(),
            element,
            memory,
        )
    }

    /// Copies the proved Element and the original borrowed claim digest into the key.
    pub(super) fn element_from_stored_digest(
        source: EditionSourceKey<'_>,
        claim: &[u8; NAMESPACE_KEY_LEN],
        element: &[u8],
        memory: &'memory ScopedMemory<'resources, A>,
    ) -> Result<Self, DerivedError> {
        Self::write_element(source, claim, element.len() as u64, memory, |bytes| {
            bytes.copy_from_slice(element);
            Ok(())
        })
    }

    fn write_element(
        source: EditionSourceKey<'_>,
        claim: &[u8; NAMESPACE_KEY_LEN],
        count: u64,
        memory: &'memory ScopedMemory<'resources, A>,
        write: impl FnOnce(&mut [u8]) -> Result<(), DerivedError>,
    ) -> Result<Self, DerivedError> {
        let temporary = memory
            .reserve(precision_wire_model::checked_workspace_size(
                0,
                &[
                    size_of_val(&write),
                    size_of::<EditionIndexKeyError>(),
                    size_of::<Vec<u8>>(),
                    size_of::<(u64, u32, usize, usize)>(),
                    size_of::<Result<Self, DerivedError>>(),
                ],
            )?)
            .map_err(Into::<DerivedError>::into)?;
        let declared = u32::try_from(count).map_err(|source| {
            row_failure(EditionIndexKeyError::EncodingLength { count, source })
        })?;
        let (element_bytes, key_bytes) = element_shape(declared).map_err(row_failure)?;
        let reservation = memory
            .reserve(add(size_of::<Self>() as u64, key_bytes as u64)?)
            .map_err(Into::<DerivedError>::into)?;
        let element_end = ELEMENT_LENGTH_BYTES + element_bytes;
        let mut bytes = vec![0; key_bytes];
        bytes
            .first_chunk_mut::<ELEMENT_LENGTH_BYTES>()
            .ok_or(DerivedError::UnreportedSourceInspection)?
            .copy_from_slice(&declared.to_be_bytes());
        write(
            bytes
                .get_mut(ELEMENT_LENGTH_BYTES..element_end)
                .ok_or(DerivedError::UnreportedSourceInspection)?,
        )?;
        source.write_key(
            bytes
                .get_mut(element_end..)
                .and_then(|suffix| suffix.first_chunk_mut())
                .ok_or(DerivedError::UnreportedSourceInspection)?,
        );
        bytes
            .last_chunk_mut::<NAMESPACE_KEY_LEN>()
            .ok_or(DerivedError::UnreportedSourceInspection)?
            .copy_from_slice(claim);
        let key = Self {
            bytes: IndexKeyBytes::Element { bytes, element_end },
            _reservation: reservation,
        };
        drop(temporary);
        Ok(key)
    }
}

impl<A: ResourceAdmission + ?Sized> ReservedIndexKey<'_, '_, A> {
    /// Complete source-bound bytes, borrowed while their admission remains live.
    pub(crate) fn as_slice(&self) -> &[u8] {
        match &self.bytes {
            IndexKeyBytes::Owner(bytes) => bytes.as_bytes(),
            IndexKeyBytes::Element { bytes, .. } => bytes,
        }
    }

    /// Original encoded element prefix, absent for an owner key.
    pub(crate) fn encoded_element(&self) -> Option<&[u8]> {
        match &self.bytes {
            IndexKeyBytes::Owner(_) => None,
            IndexKeyBytes::Element { bytes, element_end } => {
                bytes.get(ELEMENT_LENGTH_BYTES..*element_end)
            }
        }
    }
}

#[cfg(test)]
mod tests;
