use std::cmp::Ordering;

use precision_resource_bounds::{MemoryReservation, ResourceAdmission};

use super::checked_value_contest::CheckedValueContest;
use super::resolution_admission_error::ResolutionAdmissionError;
use super::scalar_value::ScalarValue;
use super::value_support::ValueSupport;
use crate::{ClaimId, FunctionBody};

/// A function-body scalar with every copied body and support reservation live.
pub(super) struct ScopedFunctionScalar<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized>
{
    contest: CheckedValueContest<'claims, 'memory, 'resources, A, FunctionBody>,
    value: ScalarValue<FunctionBody>,
    _bodies: Vec<MemoryReservation<'memory, 'resources, A>>,
    _reservation: MemoryReservation<'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedFunctionScalar<'claims, 'memory, 'resources, A>
{
    /// Materializes canonical bodies and claim support under the original account.
    #[expect(
        clippy::indexing_slicing,
        reason = "the contenders are positions of the proposals"
    )]
    #[expect(
        clippy::too_many_lines,
        reason = "one admission and the releases of its guards stay in one body, where their order reads"
    )]
    pub(super) fn from_contest<E>(
        contest: CheckedValueContest<'claims, 'memory, 'resources, A, FunctionBody>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let memory = contest.claims.memory;
        let frame_bytes = size_of::<Self>()
            - size_of::<CheckedValueContest<'claims, 'memory, 'resources, A, FunctionBody>>();
        let frame = memory
            .reserve(frame_bytes as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let _scratch_frame = memory
            .reserve(
                (size_of::<Option<ValueSupport<FunctionBody>>>()
                    + size_of::<Vec<ValueSupport<FunctionBody>>>()
                    + size_of::<Vec<MemoryReservation<'_, '_, A>>>()
                    + size_of::<Vec<ClaimId>>()
                    + size_of::<MemoryReservation<'_, '_, A>>()) as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut groups = usize::from(!contest.contenders.is_empty());
        for pair in contest.contenders.windows(2) {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            let left = contest.claims.proposals[pair[0]].value;
            let right = contest.claims.proposals[pair[1]].value;
            if left
                .compare_checked(right, checkpoint)
                .map_err(ResolutionAdmissionError::Stopped)?
                != Ordering::Equal
            {
                groups += 1;
            }
        }
        let mut reservation = memory.empty_reservation();
        let guard_bytes = memory
            .checked_product(
                groups as u64,
                size_of::<MemoryReservation<'_, '_, A>>() as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        reservation
            .grow(guard_bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut body_reservations = Vec::new();
        body_reservations
            .try_reserve_exact(groups)
            .map_err(ResolutionAdmissionError::Allocation)?;
        let mut candidates = Vec::new();
        if groups > 1 {
            let bytes = memory
                .checked_product(
                    groups as u64,
                    size_of::<ValueSupport<FunctionBody>>() as u64,
                )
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
            let body = contest.claims.proposals[contest.contenders[start]].value;
            let mut end = start + 1;
            while end < contest.contenders.len() {
                checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                let candidate = contest.claims.proposals[contest.contenders[end]].value;
                if body
                    .compare_checked(candidate, checkpoint)
                    .map_err(ResolutionAdmissionError::Stopped)?
                    != Ordering::Equal
                {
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
            let copied = crate::value::ScopedFunctionBody::copy(body, memory, checkpoint).map_err(
                |error| match error {
                    crate::value::ScopedFunctionBodyError::Stopped(source) => {
                        ResolutionAdmissionError::Stopped(source)
                    }
                    crate::value::ScopedFunctionBodyError::Allocation(source) => {
                        ResolutionAdmissionError::Allocation(source)
                    }
                },
            )?;
            let (body, body_reservation, body_frame) = copied.into_parts();
            let support = ValueSupport::builder().value(body).claims(claims).build();
            if groups == 1 {
                sole = Some(support);
            } else {
                candidates.push(support);
            }
            body_reservations.push(body_reservation);
            drop(body_frame);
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
            _bodies: body_reservations,
            _reservation: reservation,
            _frame: frame,
        })
    }

    /// Complete scalar while its nested source and output allocations remain admitted.
    pub(super) fn value(&self) -> &ScalarValue<FunctionBody> {
        &self.value
    }

    /// Original contest retaining all standings and participants.
    pub(super) fn contest(
        &self,
    ) -> &CheckedValueContest<'claims, 'memory, 'resources, A, FunctionBody> {
        &self.contest
    }
}
