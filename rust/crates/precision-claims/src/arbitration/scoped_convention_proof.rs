use std::cmp::Ordering;

use precision_resource_bounds::{MemoryReservation, ResourceAdmission};

use super::assessed_claim::{AssessedClaim, Assessment};
use super::conflict_category::ConflictCategory;
use super::conflict_id::ConflictId;
use super::conflict_outcome::ConflictOutcome;
use super::convention_support_claims::next_claim;
use super::resolution_admission_error::ResolutionAdmissionError;
use super::scoped_convention_scalar::ScopedConventionScalar;
use super::scoped_convention_scalar_value::ScopedConventionScalarValue;
use super::scoped_convention_support::ScopedConventionSupport;
use crate::value::ConventionAssertionBorrowed;
use crate::{ClaimId, ConventionAssertion, FactKey, FactValue, SourceClass};

/// Retained effective and binary proof evidence for one convention conflict.
pub(super) struct ScopedConventionProof<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "gap: no production path reads the conflicts of the checked resolution yet; the parity tests do"
        )
    )]
    id: ConflictId,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "gap: no production path reads the conflicts of the checked resolution yet; the parity tests do"
        )
    )]
    fact: FactKey,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "gap: no production path reads the conflicts of the checked resolution yet; the parity tests do"
        )
    )]
    outcome: ConflictOutcome,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "gap: no production path reads the conflicts of the checked resolution yet; the parity tests do"
        )
    )]
    claims: Vec<ClaimId>,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "gap: no production path reads the conflicts of the checked resolution yet; the parity tests do"
        )
    )]
    effective: Vec<ScopedConventionSupport<'memory, 'resources, A>>,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "gap: no production path reads the conflicts of the checked resolution yet; the parity tests do"
        )
    )]
    proofs: Vec<ScopedConventionSupport<'memory, 'resources, A>>,
    _claims: MemoryReservation<'memory, 'resources, A>,
    _chosen: MemoryReservation<'memory, 'resources, A>,
    _effective_slots: MemoryReservation<'memory, 'resources, A>,
    _proof_slots: MemoryReservation<'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedConventionProof<'memory, 'resources, A>
{
    /// Retains every selected value contradicted by eligible binary evidence.
    #[expect(
        clippy::indexing_slicing,
        reason = "the evidence indices are positions of the assessed claims"
    )]
    #[expect(
        clippy::too_many_lines,
        reason = "one admission and the releases of its guards stay in one body, where their order reads"
    )]
    pub(super) fn collect<E>(
        fact: FactKey,
        scalar: &ScopedConventionScalar<'_, 'memory, 'resources, A>,
        assessed: &[AssessedClaim<'_>],
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Option<Self>, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let supports = match scalar.value() {
            ScopedConventionScalarValue::Absent => return Ok(None),
            ScopedConventionScalarValue::Resolved(support) => std::slice::from_ref(support),
            ScopedConventionScalarValue::Unresolved(supports) => supports.as_slice(),
        };
        let memory = scalar.contest().claims.memory;
        let _scratch_frame = memory
            .reserve(
                (size_of::<Vec<usize>>()
                    + size_of::<MemoryReservation<'_, '_, A>>()
                    + size_of::<Option<ClaimId>>()) as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let Some(evidence) = super::constraint::EvidenceIndex::collect(
            assessed.len(),
            memory,
            &mut |index, checkpoint| match proof(&assessed[index]) {
                Some(assertion) => contradicts_any(assertion, supports, &mut || checkpoint()),
                None => Ok(false),
            },
            &mut |left, right, checkpoint| {
                let left_value = proof(&assessed[left])
                    .ok_or(ResolutionAdmissionError::EmptyConventionContender)?;
                let right_value = proof(&assessed[right])
                    .ok_or(ResolutionAdmissionError::EmptyConventionContender)?;
                left_value
                    .compare_checked(right_value, &mut || checkpoint())
                    .map_err(ResolutionAdmissionError::Stopped)
            },
            &|index| assessed[index].claim.id(),
            checkpoint,
        )?
        else {
            return Ok(None);
        };
        let indices = evidence.indices();
        let groups = evidence.groups();
        let mut effective_count = 0;
        for support in supports {
            if contradicted_by_any(support, indices, assessed, checkpoint)? {
                effective_count =
                    super::checked_entry_count::checked_increment(effective_count, memory)?;
            }
        }
        let frame = memory
            .reserve(size_of::<Self>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let slot_size = size_of::<ScopedConventionSupport<'memory, 'resources, A>>() as u64;
        let effective_bytes = memory
            .checked_product(effective_count as u64, slot_size)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let proof_bytes = memory
            .checked_product(groups as u64, slot_size)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut effective_slots = memory
            .reserve(effective_bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut proof_slots = memory
            .reserve(proof_bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut effective = Vec::new();
        effective
            .try_reserve_exact(effective_count)
            .map_err(ResolutionAdmissionError::Allocation)?;
        let mut proofs = Vec::new();
        proofs
            .try_reserve_exact(groups)
            .map_err(ResolutionAdmissionError::Allocation)?;
        for support in supports {
            if contradicted_by_any(support, indices, assessed, checkpoint)? {
                let copy = ScopedConventionSupport::copy(
                    support.assertion().borrowed(),
                    support.claims().len(),
                    support.claims().iter().copied(),
                    memory,
                    checkpoint,
                )?;
                effective.push(copy);
                if !effective_slots.shrink(slot_size) {
                    return Err(ResolutionAdmissionError::ConventionSlotAccounting);
                }
            }
        }
        let mut start = 0;
        while start < indices.len() {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            let source = proof(&assessed[indices[start]])
                .ok_or(ResolutionAdmissionError::EmptyConventionContender)?;
            let mut end = start + 1;
            while end < indices.len() {
                checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                let next = proof(&assessed[indices[end]])
                    .ok_or(ResolutionAdmissionError::EmptyConventionContender)?;
                if source
                    .compare_checked(next, checkpoint)
                    .map_err(ResolutionAdmissionError::Stopped)?
                    != Ordering::Equal
                {
                    break;
                }
                end += 1;
            }
            let mut count = 0;
            let mut last = None;
            for &index in &indices[start..end] {
                checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                let identity = assessed[index].claim.id();
                if last != Some(identity) {
                    count = super::checked_entry_count::checked_increment(count, memory)?;
                    last = Some(identity);
                }
            }
            let mut last = None;
            let identities = indices[start..end]
                .iter()
                .map(|&index| assessed[index].claim.id())
                .filter(|identity| {
                    let include = last != Some(*identity);
                    last = Some(*identity);
                    include
                });
            let copy = ScopedConventionSupport::copy(
                ConventionAssertionBorrowed::from(source),
                count,
                identities,
                memory,
                checkpoint,
            )?;
            proofs.push(copy);
            if !proof_slots.shrink(slot_size) {
                return Err(ResolutionAdmissionError::ConventionSlotAccounting);
            }
            start = end;
        }
        let support_count =
            super::checked_entry_count::checked_add(effective.len(), proofs.len(), memory)?;
        let cursor_bytes = memory
            .checked_product(support_count as u64, size_of::<usize>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let _cursor_guard = memory
            .reserve(cursor_bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut cursors = Vec::new();
        cursors
            .try_reserve_exact(support_count)
            .map_err(ResolutionAdmissionError::Allocation)?;
        for _ in 0..support_count {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            cursors.push(0);
        }
        let mut count = 0;
        while next_claim(&effective, &proofs, &mut cursors, checkpoint)
            .map_err(ResolutionAdmissionError::Stopped)?
            .is_some()
        {
            count = super::checked_entry_count::checked_increment(count, memory)?;
        }
        for cursor in &mut cursors {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            *cursor = 0;
        }
        let claim_bytes = memory
            .checked_product(count as u64, size_of::<ClaimId>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let claims_guard = memory
            .reserve(claim_bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut claims = Vec::new();
        claims
            .try_reserve_exact(count)
            .map_err(ResolutionAdmissionError::Allocation)?;
        while let Some(claim) = next_claim(&effective, &proofs, &mut cursors, checkpoint)
            .map_err(ResolutionAdmissionError::Stopped)?
        {
            if claims.len() == count {
                let actual = super::checked_entry_count::checked_increment(count, memory)?;
                return Err(ResolutionAdmissionError::ConventionSupportReplay {
                    expected: count,
                    actual,
                });
            }
            claims.push(claim);
        }
        if claims.len() != count {
            return Err(ResolutionAdmissionError::ConventionSupportReplay {
                expected: count,
                actual: claims.len(),
            });
        }
        let mut chosen_guard = memory.empty_reservation();
        let outcome = match scalar.value() {
            ScopedConventionScalarValue::Resolved(support) => {
                let bytes = memory
                    .checked_product(support.claims().len() as u64, size_of::<ClaimId>() as u64)
                    .map_err(E::from)
                    .map_err(ResolutionAdmissionError::Stopped)?;
                chosen_guard
                    .grow(bytes)
                    .map_err(E::from)
                    .map_err(ResolutionAdmissionError::Stopped)?;
                let mut chosen = Vec::new();
                chosen
                    .try_reserve_exact(support.claims().len())
                    .map_err(ResolutionAdmissionError::Allocation)?;
                for &claim in support.claims() {
                    checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                    chosen.push(claim);
                }
                ConflictOutcome::Chosen { claims: chosen }
            }
            ScopedConventionScalarValue::Absent | ScopedConventionScalarValue::Unresolved(_) => {
                ConflictOutcome::Unresolved
            }
        };
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let _hasher = memory
            .reserve(size_of::<crate::claims::IdHasher>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let id = ConflictId::derive_checked(
            &fact,
            ConflictCategory::ConstraintViolation,
            &claims,
            checkpoint,
        )
        .map_err(ResolutionAdmissionError::Stopped)?;
        Ok(Some(Self {
            id,
            fact,
            outcome,
            claims,
            effective,
            proofs,
            _claims: claims_guard,
            _chosen: chosen_guard,
            _effective_slots: effective_slots,
            _proof_slots: proof_slots,
            _frame: frame,
        }))
    }

    #[cfg(test)]
    pub(super) fn id(&self) -> ConflictId {
        self.id
    }
    #[cfg(test)]
    pub(super) fn fact(&self) -> FactKey {
        self.fact
    }
    #[cfg(test)]
    pub(super) fn outcome(&self) -> &ConflictOutcome {
        &self.outcome
    }
    #[cfg(test)]
    pub(super) fn claims(&self) -> &[ClaimId] {
        &self.claims
    }
    #[cfg(test)]
    pub(super) fn effective(&self) -> &[ScopedConventionSupport<'memory, 'resources, A>] {
        &self.effective
    }
    #[cfg(test)]
    pub(super) fn proofs(&self) -> &[ScopedConventionSupport<'memory, 'resources, A>] {
        &self.proofs
    }
}

fn proof<'claims>(entry: &AssessedClaim<'claims>) -> Option<&'claims ConventionAssertion> {
    if !matches!(entry.assessment, Assessment::Live(_) | Assessment::Unranked)
        || entry.claim.content().source() != SourceClass::BinaryDerivedProof
    {
        return None;
    }
    let FactValue::CallingConvention { assertion } = entry.claim.content().value() else {
        return None;
    };
    Some(assertion)
}

fn contradicts_any<A: ResourceAdmission + ?Sized, E: std::error::Error + 'static>(
    proof: &ConventionAssertion,
    supports: &[ScopedConventionSupport<'_, '_, A>],
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<bool, ResolutionAdmissionError<E>> {
    for support in supports {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        if ConventionAssertionBorrowed::from(proof)
            .contradicts_checked(support.assertion().borrowed(), checkpoint)
            .map_err(ResolutionAdmissionError::Stopped)?
        {
            return Ok(true);
        }
    }
    Ok(false)
}

#[expect(
    clippy::indexing_slicing,
    reason = "the evidence indices are positions of the assessed claims"
)]
fn contradicted_by_any<A: ResourceAdmission + ?Sized, E: std::error::Error + 'static>(
    support: &ScopedConventionSupport<'_, '_, A>,
    indices: &[usize],
    assessed: &[AssessedClaim<'_>],
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<bool, ResolutionAdmissionError<E>> {
    for &index in indices {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let assertion =
            proof(&assessed[index]).ok_or(ResolutionAdmissionError::EmptyConventionContender)?;
        if ConventionAssertionBorrowed::from(assertion)
            .contradicts_checked(support.assertion().borrowed(), checkpoint)
            .map_err(ResolutionAdmissionError::Stopped)?
        {
            return Ok(true);
        }
    }
    Ok(false)
}
