use std::{collections::TryReserveError, ops::ControlFlow};

use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};
use precision_wire_model::{ProjectionError, projection_checkpoint};
use triomphe::UniqueArc;

use super::keys::NAMESPACE_KEY_LEN;
use crate::{DerivedError, JournalError};

/// The fixed owner-index width also covers controls, production keys and short malformed spellings.
pub(super) const INLINE_BYTES: usize = 3 * NAMESPACE_KEY_LEN;

/// Exact resume bytes for a raw shape whose grammar may be variable or malformed.
pub(super) enum RawResumeKey<
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
    const INLINE: usize = INLINE_BYTES,
> {
    Inline([u8; INLINE]),
    Overflow(UniqueArc<OverflowRawKey<'memory, 'resources, A>>),
}

pub(super) struct OverflowRawKey<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    bytes: Vec<u8>,
    _admitted: MemoryReservation<'memory, 'resources, A>,
}

/// Failures produced while retaining one exact key from a borrowed row.
pub(super) enum RawResumeKeyReadFailure<Admission> {
    Projection(ProjectionError),
    SizeOverflow { current: u64, additional: u64 },
    Admission(Admission),
    Bytes(TryReserveError),
    Owner(triomphe::AllocError),
}

impl<Admission: Into<DerivedError>> From<RawResumeKeyReadFailure<Admission>> for DerivedError {
    fn from(source: RawResumeKeyReadFailure<Admission>) -> Self {
        match source {
            RawResumeKeyReadFailure::Projection(source) => source.into(),
            RawResumeKeyReadFailure::SizeOverflow {
                current,
                additional,
            } => Self::AccountingOverflow {
                current,
                additional,
            },
            RawResumeKeyReadFailure::Admission(source) => source.into(),
            RawResumeKeyReadFailure::Bytes(source) => Self::CatalogPlanAllocation { source },
            RawResumeKeyReadFailure::Owner(source) => Self::RawResumeKeyAllocation(source),
        }
    }
}

impl<'memory, 'resources, A, const INLINE: usize> RawResumeKey<'memory, 'resources, A, INLINE>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    #[cfg(test)]
    pub(super) fn overflow_bytes(length: usize) -> Result<u64, DerivedError> {
        Self::overflow_charge(length).map_err(Into::into)
    }

    fn overflow_charge(length: usize) -> Result<u64, RawResumeKeyReadFailure<A::Error>> {
        let owner = crate::derived::shared_allocation_size::<OverflowRawKey<'_, '_, A>>().ok_or(
            RawResumeKeyReadFailure::Projection(ProjectionError::WorkspaceSizeOverflow),
        )?;
        let additional = length as u64;
        owner
            .checked_add(additional)
            .ok_or(RawResumeKeyReadFailure::SizeOverflow {
                current: owner,
                additional,
            })
    }

    pub(super) fn read(
        raw: &[u8],
        memory: &'memory ScopedMemory<'resources, A>,
    ) -> Result<ControlFlow<(), Self>, JournalError> {
        Self::read_original(raw, memory).map_err(|source| DerivedError::from(source).into())
    }

    pub(super) fn read_original(
        raw: &[u8],
        memory: &'memory ScopedMemory<'resources, A>,
    ) -> Result<ControlFlow<(), Self>, RawResumeKeyReadFailure<A::Error>> {
        let mut inline = [0; INLINE];
        if let Some(bytes) = inline.get_mut(..raw.len()) {
            bytes.copy_from_slice(raw);
            return Ok(ControlFlow::Continue(Self::Inline(inline)));
        }
        let admission = memory.reserve(Self::overflow_charge(raw.len())?);
        if projection_checkpoint()
            .map_err(RawResumeKeyReadFailure::Projection)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let admitted = admission.map_err(RawResumeKeyReadFailure::Admission)?;
        let mut bytes = Vec::new();
        // A fresh Vec receives the exact requested layout from the pinned allocator.
        bytes
            .try_reserve_exact(raw.len())
            .map_err(RawResumeKeyReadFailure::Bytes)?;
        bytes.extend_from_slice(raw);
        let overflow = UniqueArc::try_new(OverflowRawKey {
            bytes,
            _admitted: admitted,
        })
        .map_err(RawResumeKeyReadFailure::Owner)?;
        Ok(ControlFlow::Continue(Self::Overflow(overflow)))
    }
}

impl<A: ResourceAdmission + ?Sized, const INLINE: usize> AsRef<[u8]>
    for RawResumeKey<'_, '_, A, INLINE>
{
    fn as_ref(&self) -> &[u8] {
        match self {
            Self::Inline(bytes) => bytes,
            Self::Overflow(overflow) => &overflow.bytes,
        }
    }
}

impl<A: ResourceAdmission + ?Sized, const INLINE: usize> AsMut<[u8]>
    for RawResumeKey<'_, '_, A, INLINE>
{
    fn as_mut(&mut self) -> &mut [u8] {
        match self {
            Self::Inline(bytes) => bytes,
            Self::Overflow(overflow) => &mut overflow.bytes,
        }
    }
}
