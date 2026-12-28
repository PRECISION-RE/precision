use precision_resource_bounds::{MemoryReservation, ResourceAdmission};

use super::checked_value_contest::CheckedValueContest;
use super::resolution_admission_error::ResolutionAdmissionError;
use super::scoped_scalar_support::ScopedScalarSupport;
use super::scoped_scalar_value::ScopedScalarValue;

/// Ordered scalar supports retained under their original account.
pub(super) struct ScopedScalar<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized, T, S> {
    contest: CheckedValueContest<'claims, 'memory, 'resources, A, T>,
    value: ScopedScalarValue<S>,
    _unused_slots: MemoryReservation<'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized, T, S> std::fmt::Debug for ScopedScalar<'_, '_, '_, A, T, S> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScopedScalar")
            .finish_non_exhaustive()
    }
}

impl<A: ResourceAdmission + ?Sized, T, S: precision_wire_model::WireValue>
    precision_wire_model::WireValue for ScopedScalar<'_, '_, '_, A, T, S>
{
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        use super::scalar_value_projection::ScalarValueProjection;
        let projection = match &self.value {
            ScopedScalarValue::Absent => ScalarValueProjection::Absent,
            ScopedScalarValue::Resolved(support) => ScalarValueProjection::Resolved(support),
            ScopedScalarValue::Unresolved(candidates) => {
                ScalarValueProjection::Unresolved(candidates)
            }
        };
        precision_wire_model::WireValue::visit_root(&projection, visitor)
    }
}

impl<'claims, 'memory, 'resources, A, T, S> ScopedScalar<'claims, 'memory, 'resources, A, T, S>
where
    A: ResourceAdmission + ?Sized,
    S: ScopedScalarSupport<'memory, 'resources, A, T>,
{
    /// Copies complete contender groups while retaining each assertion owner.
    #[expect(
        clippy::indexing_slicing,
        reason = "a contender group is a range of the contenders"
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
        let mut compare = |left: &T, right: &T, checkpoint: &mut dyn FnMut() -> Result<(), E>| {
            S::compare(left, right, checkpoint)
        };
        let _group_frame = memory
            .reserve(
                (size_of::<[usize; 4]>()
                    + size_of::<Option<std::ops::Range<usize>>>()
                    + size_of_val(&compare)) as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let groups = super::contender_groups::count_groups(&contest, &mut compare, checkpoint)?;
        let inline_support = if groups == 1 { size_of::<S>() } else { 0 };
        let frame_bytes = size_of::<Self>()
            - size_of::<CheckedValueContest<'claims, 'memory, 'resources, A, T>>()
            - inline_support;
        let frame = memory
            .reserve(frame_bytes as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let _scratch_frame = memory
            .reserve(
                (size_of::<Vec<S>>()
                    + size_of::<Option<S>>()
                    + size_of::<MemoryReservation<'memory, 'resources, A>>())
                    as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut unused_slots = memory.empty_reservation();
        let mut candidates = Vec::new();
        if groups > 1 {
            let bytes = memory
                .checked_product(groups as u64, size_of::<S>() as u64)
                .map_err(E::from)
                .map_err(ResolutionAdmissionError::Stopped)?;
            unused_slots
                .grow(bytes)
                .map_err(E::from)
                .map_err(ResolutionAdmissionError::Stopped)?;
            candidates
                .try_reserve_exact(groups)
                .map_err(ResolutionAdmissionError::Allocation)?;
        }
        let mut sole = None;
        let mut cursor = 0;
        while let Some(group) =
            super::contender_groups::next_group(&contest, &mut cursor, &mut compare, checkpoint)?
        {
            let support = S::from_contenders(&contest, &contest.contenders[group], checkpoint)?;
            if groups == 1 {
                sole = Some(support);
            } else {
                candidates.push(support);
                if !unused_slots.shrink(size_of::<S>() as u64) {
                    return Err(ResolutionAdmissionError::ScalarSlotAccounting);
                }
            }
        }
        let value = if groups == 0 {
            ScopedScalarValue::Absent
        } else if let Some(support) = sole {
            ScopedScalarValue::Resolved(support)
        } else {
            ScopedScalarValue::Unresolved(candidates)
        };
        Ok(Self {
            contest,
            value,
            _unused_slots: unused_slots,
            _frame: frame,
        })
    }

    pub(super) fn value(&self) -> &ScopedScalarValue<S> {
        &self.value
    }
    pub(super) fn contest(&self) -> &CheckedValueContest<'claims, 'memory, 'resources, A, T> {
        &self.contest
    }
}
