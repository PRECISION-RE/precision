use std::cmp::Ordering;

use precision_resource_bounds::{MemoryReservation, ResourceAdmission};

use super::checked_value_contest::CheckedValueContest;
use super::fixed_scalar::FixedScalar;
use super::resolution_admission_error::ResolutionAdmissionError;
use super::scalar_value::ScalarValue;
use super::value_support::ValueSupport;
use crate::ClaimId;

/// A fixed-size scalar and its source contest retained under one account.
pub(super) struct ScopedFixedScalar<
    'claims,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
    T: FixedScalar,
> {
    contest: CheckedValueContest<'claims, 'memory, 'resources, A, T>,
    value: ScalarValue<T>,
    _reservation: MemoryReservation<'memory, 'resources, A>,
    frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized, T: FixedScalar>
    ScopedFixedScalar<'claims, 'memory, 'resources, A, T>
{
    /// Constructs the same ordered scalar support without unadmitted copies.
    #[expect(
        clippy::indexing_slicing,
        reason = "the contenders are positions of the proposals"
    )]
    pub(super) fn from_contest<E>(
        contest: CheckedValueContest<'claims, 'memory, 'resources, A, T>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let memory = contest.claims.memory;
        let frame_bytes = size_of::<Self>()
            - size_of::<CheckedValueContest<'claims, 'memory, 'resources, A, T>>();
        let frame = memory
            .reserve(frame_bytes as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let _scratch_frame = memory
            .reserve(
                (size_of::<Option<ValueSupport<T>>>()
                    + size_of::<Vec<ValueSupport<T>>>()
                    + size_of::<Vec<ClaimId>>()
                    + size_of::<MemoryReservation<'_, '_, A>>()) as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut reservation = memory.empty_reservation();
        let mut groups = usize::from(!contest.contenders.is_empty());
        for pair in contest.contenders.windows(2) {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            let left = contest.claims.proposals[pair[0]].value;
            let right = contest.claims.proposals[pair[1]].value;
            if left.cmp(right) != Ordering::Equal {
                groups += 1;
            }
        }
        let mut candidates = Vec::new();
        if groups > 1 {
            let bytes = memory
                .checked_product(groups as u64, size_of::<ValueSupport<T>>() as u64)
                .map_err(E::from)
                .map_err(ResolutionAdmissionError::Stopped)?;
            reservation
                .grow(bytes)
                .map_err(E::from)
                .map_err(ResolutionAdmissionError::Stopped)?;
            candidates
                .try_reserve_exact(groups)
                .map_err(ResolutionAdmissionError::Allocation)?;
        }
        let mut sole = None;
        let mut start = 0usize;
        while start < contest.contenders.len() {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            let value = contest.claims.proposals[contest.contenders[start]].value;
            let mut end = start + 1;
            while end < contest.contenders.len() {
                checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                let candidate = contest.claims.proposals[contest.contenders[end]].value;
                if value.cmp(candidate) != Ordering::Equal {
                    break;
                }
                end += 1;
            }
            let count = end - start;
            let bytes = memory
                .checked_product(count as u64, size_of::<ClaimId>() as u64)
                .map_err(E::from)
                .map_err(ResolutionAdmissionError::Stopped)?;
            reservation
                .grow(bytes)
                .map_err(E::from)
                .map_err(ResolutionAdmissionError::Stopped)?;
            let mut claims = Vec::new();
            claims
                .try_reserve_exact(count)
                .map_err(ResolutionAdmissionError::Allocation)?;
            for &index in &contest.contenders[start..end] {
                checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                claims.push(contest.claims.proposals[index].claim);
            }
            let support = ValueSupport::builder().value(*value).claims(claims).build();
            if groups == 1 {
                sole = Some(support);
            } else {
                candidates.push(support);
            }
            start = end;
        }
        let value = if groups == 0 {
            ScalarValue::Absent
        } else if let Some(support) = sole {
            ScalarValue::Resolved { support }
        } else {
            ScalarValue::Unresolved { candidates }
        };
        Ok(Self {
            contest,
            value,
            _reservation: reservation,
            frame,
        })
    }

    /// The scalar while all nested storage remains admitted.
    pub(super) fn value(&self) -> &ScalarValue<T> {
        &self.value
    }

    /// The still-live contest supplying standings and conflict evidence.
    pub(super) fn contest(&self) -> &CheckedValueContest<'claims, 'memory, 'resources, A, T> {
        &self.contest
    }

    pub(super) fn retire_inline_frames(&mut self) {
        self.contest.retire_inline_frames();
        self.frame.release_all();
    }
}
