use std::cmp::Ordering;

use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};

use super::super::resolution_admission_error::ResolutionAdmissionError;
use super::constraint_witness_candidates::ConstraintWitnessCandidates;

/// Distinct contextual witnesses retained in semantic order.
pub(in crate::arbitration) struct ScopedConstraintWitnesses<
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
    W,
> {
    witnesses: Vec<W>,
    _unused_slots: MemoryReservation<'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized, W>
    ScopedConstraintWitnesses<'memory, 'resources, A, W>
{
    /// Counts and retains each distinct witness under its original account.
    #[expect(
        clippy::indexing_slicing,
        reason = "the position counts down from the last witness"
    )]
    pub(in crate::arbitration) fn collect<E, C>(
        candidates: &C,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
        C: ConstraintWitnessCandidates<E, Witness = W>,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let frame = memory
            .reserve(size_of::<Self>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let option_frames = size_of::<[Option<W>; 2]>() - size_of::<[W; 2]>();
        let scratch = memory
            .reserve(
                (size_of::<Vec<W>>()
                    + size_of::<MemoryReservation<'memory, 'resources, A>>()
                    + size_of::<[usize; 4]>()
                    + option_frames) as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut count = 0;
        for declaration in 0..candidates.declaration_count() {
            for evidence in 0..candidates.evidence_count() {
                if let Some(candidate) = candidates.witness(declaration, evidence, checkpoint)?
                    && !has_earlier(candidates, declaration, evidence, &candidate, checkpoint)?
                {
                    count = super::super::checked_entry_count::checked_increment(count, memory)?;
                }
            }
        }
        let slot_size = size_of::<W>() as u64;
        let bytes = memory
            .checked_product(count as u64, slot_size)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut unused_slots = memory
            .reserve(bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut witnesses = Vec::new();
        witnesses
            .try_reserve_exact(count)
            .map_err(ResolutionAdmissionError::Allocation)?;
        for declaration in 0..candidates.declaration_count() {
            for evidence in 0..candidates.evidence_count() {
                if let Some(candidate) = candidates.witness(declaration, evidence, checkpoint)?
                    && !has_earlier(candidates, declaration, evidence, &candidate, checkpoint)?
                {
                    if witnesses.len() == count {
                        let actual =
                            super::super::checked_entry_count::checked_increment(count, memory)?;
                        return Err(ResolutionAdmissionError::ConstraintSupportReplay {
                            expected: count,
                            actual,
                        });
                    }
                    witnesses.push(candidate);
                    if !unused_slots.shrink(slot_size) {
                        return Err(ResolutionAdmissionError::ConstraintSlotAccounting);
                    }
                    let mut position = witnesses.len() - 1;
                    while position > 0 {
                        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                        if candidates.compare(
                            &witnesses[position - 1],
                            &witnesses[position],
                            checkpoint,
                        )? != Ordering::Greater
                        {
                            break;
                        }
                        witnesses.swap(position - 1, position);
                        position -= 1;
                    }
                }
            }
        }
        if witnesses.len() != count {
            return Err(ResolutionAdmissionError::ConstraintSupportReplay {
                expected: count,
                actual: witnesses.len(),
            });
        }
        drop(scratch);
        Ok(Self {
            witnesses,
            _unused_slots: unused_slots,
            _frame: frame,
        })
    }

    pub(in crate::arbitration) fn witnesses(&self) -> &[W] {
        &self.witnesses
    }
}

fn has_earlier<E, C>(
    candidates: &C,
    declaration: usize,
    evidence: usize,
    candidate: &C::Witness,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<bool, ResolutionAdmissionError<E>>
where
    E: std::error::Error + 'static,
    C: ConstraintWitnessCandidates<E>,
{
    for prior_declaration in 0..=declaration {
        for prior_evidence in 0..candidates.evidence_count() {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            if prior_declaration == declaration && prior_evidence == evidence {
                return Ok(false);
            }
            if let Some(previous) =
                candidates.witness(prior_declaration, prior_evidence, checkpoint)?
                && candidates.compare(&previous, candidate, checkpoint)? == Ordering::Equal
            {
                return Ok(true);
            }
        }
    }
    Ok(false)
}
