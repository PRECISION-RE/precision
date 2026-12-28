use std::cmp::Ordering;

use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};

use super::checked_entry_count::checked_increment;
use super::name_support::NameSupport;
use super::resolution_admission_error::ResolutionAdmissionError;
use super::scoped_name_support::ScopedNameSupport;
use crate::{ClaimId, SymbolName};

/// Ordered copied name groups and their complete live backing.
pub(super) struct ScopedNameSupports<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    supports: Vec<NameSupport>,
    _backings: Vec<MemoryReservation<'memory, 'resources, A>>,
    _reservation: MemoryReservation<'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedNameSupports<'memory, 'resources, A>
{
    /// Groups ordered evidence while checking each text comparison and copy.
    #[expect(
        clippy::indexing_slicing,
        reason = "the group bounds stay within the pairs"
    )]
    #[expect(
        clippy::too_many_lines,
        reason = "one admission and the releases of its guards stay in one body, where their order reads"
    )]
    pub(super) fn collect<E>(
        pairs: &[(&SymbolName, ClaimId)],
        excluded: Option<&SymbolName>,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let frame = memory
            .reserve(size_of::<Self>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let scratch_frame = memory
            .reserve(
                (size_of::<Vec<ClaimId>>() + size_of::<[MemoryReservation<'_, '_, A>; 2]>()) as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut groups = 0;
        let mut guard_count = 0;
        let mut maximum = 0;
        let mut start = 0;
        while start < pairs.len() {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            let mut end = start + 1;
            while end < pairs.len() {
                checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                if pairs[start]
                    .0
                    .compare_checked(pairs[end].0, checkpoint)
                    .map_err(ResolutionAdmissionError::Stopped)?
                    != Ordering::Equal
                {
                    break;
                }
                end += 1;
            }
            let omit = match excluded {
                Some(excluded) => {
                    pairs[start]
                        .0
                        .compare_checked(excluded, checkpoint)
                        .map_err(ResolutionAdmissionError::Stopped)?
                        == Ordering::Equal
                }
                None => false,
            };
            if !omit {
                groups = checked_increment(groups, memory)?;
                guard_count = checked_increment(guard_count, memory)?;
                guard_count = checked_increment(guard_count, memory)?;
                maximum = maximum.max(end - start);
            }
            start = end;
        }
        let mut reservation = memory.empty_reservation();
        let support_bytes = memory
            .checked_product(groups as u64, size_of::<NameSupport>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        reservation
            .grow(support_bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let guard_bytes = memory
            .checked_product(
                guard_count as u64,
                size_of::<MemoryReservation<'_, '_, A>>() as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        reservation
            .grow(guard_bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let scratch_bytes = memory
            .checked_product(maximum as u64, size_of::<ClaimId>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let scratch = memory
            .reserve(scratch_bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut identities = Vec::new();
        identities
            .try_reserve_exact(maximum)
            .map_err(ResolutionAdmissionError::Allocation)?;
        let mut supports = Vec::new();
        supports
            .try_reserve_exact(groups)
            .map_err(ResolutionAdmissionError::Allocation)?;
        let mut backings = Vec::new();
        backings
            .try_reserve_exact(guard_count)
            .map_err(ResolutionAdmissionError::Allocation)?;
        let mut start = 0;
        while start < pairs.len() {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            let mut end = start + 1;
            while end < pairs.len() {
                checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                if pairs[start]
                    .0
                    .compare_checked(pairs[end].0, checkpoint)
                    .map_err(ResolutionAdmissionError::Stopped)?
                    != Ordering::Equal
                {
                    break;
                }
                end += 1;
            }
            let omit = match excluded {
                Some(excluded) => {
                    pairs[start]
                        .0
                        .compare_checked(excluded, checkpoint)
                        .map_err(ResolutionAdmissionError::Stopped)?
                        == Ordering::Equal
                }
                None => false,
            };
            if !omit {
                identities.clear();
                for (_, identity) in &pairs[start..end] {
                    checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                    identities.push(*identity);
                }
                let copied =
                    ScopedNameSupport::copy(pairs[start].0, &identities, memory, checkpoint)?;
                let (support, text, claims, support_frame) = copied.into_parts();
                supports.push(support);
                backings.push(text);
                backings.push(claims);
                drop(support_frame);
            }
            start = end;
        }
        drop(identities);
        drop(scratch);
        drop(scratch_frame);
        Ok(Self {
            supports,
            _backings: backings,
            _reservation: reservation,
            _frame: frame,
        })
    }

    /// Ordered names while their copied backing remains admitted.
    pub(super) fn supports(&self) -> &[NameSupport] {
        &self.supports
    }

    /// Borrowed wire sequence while its original backing remains admitted.
    pub(super) fn wire_supports(&self) -> &dyn precision_wire_model::WireValue {
        &self.supports
    }
}
