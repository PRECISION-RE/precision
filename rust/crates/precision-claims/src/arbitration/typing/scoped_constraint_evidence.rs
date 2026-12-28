use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};

use super::super::constraint::EvidenceIndex;
use super::super::resolution_admission_error::ResolutionAdmissionError;
use super::constraint_evidence_domain::ConstraintEvidenceDomain;

/// Contradicted declarations and grouped evidence with their original grants.
pub(in crate::arbitration) struct ScopedConstraintEvidence<
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
    S,
> {
    declarations: Vec<S>,
    evidence: Vec<S>,
    _declaration_slots: MemoryReservation<'memory, 'resources, A>,
    _evidence_slots: MemoryReservation<'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized, S>
    ScopedConstraintEvidence<'memory, 'resources, A, S>
{
    /// Retains exact declaration and evidence groups through checked replay.
    pub(in crate::arbitration) fn collect<E, D>(
        domain: &D,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Option<Self>, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
        D: ConstraintEvidenceDomain<'memory, 'resources, A, E, Support = S>,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let Some(index) = Self::eligible_evidence(domain, memory, checkpoint)? else {
            return Ok(None);
        };
        let indices = index.indices();
        let declaration_count = Self::declaration_count(domain, indices, memory, checkpoint)?;
        let frame = memory
            .reserve(size_of::<Self>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let scratch = memory
            .reserve(
                (size_of::<[Vec<S>; 2]>()
                    + size_of::<[MemoryReservation<'memory, 'resources, A>; 2]>())
                    as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let slot_size = size_of::<S>() as u64;
        let declaration_bytes = memory
            .checked_product(declaration_count as u64, slot_size)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let evidence_bytes = memory
            .checked_product(index.groups() as u64, slot_size)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut declaration_slots = memory
            .reserve(declaration_bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut evidence_slots = memory
            .reserve(evidence_bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut declarations = Vec::new();
        declarations
            .try_reserve_exact(declaration_count)
            .map_err(ResolutionAdmissionError::Allocation)?;
        let mut evidence = Vec::new();
        evidence
            .try_reserve_exact(index.groups())
            .map_err(ResolutionAdmissionError::Allocation)?;
        for declaration in 0..domain.declaration_count() {
            if contradicted(domain, declaration, indices, checkpoint)? {
                if declarations.len() == declaration_count {
                    let actual = super::super::checked_entry_count::checked_increment(
                        declaration_count,
                        memory,
                    )?;
                    return Err(ResolutionAdmissionError::ConstraintSupportReplay {
                        expected: declaration_count,
                        actual,
                    });
                }
                declarations.push(domain.copy_declaration(declaration, checkpoint)?);
                if !declaration_slots.shrink(slot_size) {
                    return Err(ResolutionAdmissionError::ConstraintSlotAccounting);
                }
            }
        }
        Self::copy_groups(
            domain,
            &index,
            memory,
            &mut evidence,
            &mut evidence_slots,
            checkpoint,
        )?;
        if declarations.len() != declaration_count {
            return Err(ResolutionAdmissionError::ConstraintSupportReplay {
                expected: declaration_count,
                actual: declarations.len(),
            });
        }
        if evidence.len() != index.groups() {
            return Err(ResolutionAdmissionError::ConstraintSupportReplay {
                expected: index.groups(),
                actual: evidence.len(),
            });
        }
        drop(scratch);
        Ok(Some(Self {
            declarations,
            evidence,
            _declaration_slots: declaration_slots,
            _evidence_slots: evidence_slots,
            _frame: frame,
        }))
    }

    /// Counts the declarations for which at least one eligible proof disagrees.
    fn declaration_count<E, D>(
        domain: &D,
        indices: &[usize],
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<usize, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
        D: ConstraintEvidenceDomain<'memory, 'resources, A, E, Support = S>,
    {
        let mut declaration_count = 0;
        for declaration in 0..domain.declaration_count() {
            if contradicted(domain, declaration, indices, checkpoint)? {
                declaration_count = super::super::checked_entry_count::checked_increment(
                    declaration_count,
                    memory,
                )?;
            }
        }
        Ok(declaration_count)
    }

    /// Selects proofs that contradict at least one declaration and groups them by semantic order.
    fn eligible_evidence<E, D>(
        domain: &D,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Option<EvidenceIndex<'memory, 'resources, A>>, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
        D: ConstraintEvidenceDomain<'memory, 'resources, A, E, Support = S>,
    {
        EvidenceIndex::collect(
            domain.source_count(),
            memory,
            &mut |position, checkpoint| {
                if !domain.eligible(position, checkpoint)? {
                    return Ok(false);
                }
                let Some(proof) = domain.proof(position) else {
                    return Ok(false);
                };
                for declaration in 0..domain.declaration_count() {
                    if domain.contradicts(proof, declaration, checkpoint)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            },
            &mut |left, right, checkpoint| {
                let left = domain
                    .proof(left)
                    .ok_or_else(|| domain.missing_evidence())?;
                let right = domain
                    .proof(right)
                    .ok_or_else(|| domain.missing_evidence())?;
                domain.compare(left, right, checkpoint)
            },
            &|position| domain.claim(position),
            checkpoint,
        )
    }

    /// Each run of equal proofs supplies one group with the original claims in index order.
    #[expect(
        clippy::indexing_slicing,
        reason = "the group bounds stay within the indices"
    )]
    fn copy_groups<E, D>(
        domain: &D,
        index: &EvidenceIndex<'memory, 'resources, A>,
        memory: &'memory ScopedMemory<'resources, A>,
        evidence: &mut Vec<S>,
        evidence_slots: &mut MemoryReservation<'memory, 'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<(), ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
        D: ConstraintEvidenceDomain<'memory, 'resources, A, E, Support = S>,
    {
        let indices = index.indices();
        let mut start = 0;
        while start < indices.len() {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            let proof = domain
                .proof(indices[start])
                .ok_or_else(|| domain.missing_evidence())?;
            let mut end = start + 1;
            while end < indices.len() {
                checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                let next = domain
                    .proof(indices[end])
                    .ok_or_else(|| domain.missing_evidence())?;
                if domain.compare(proof, next, checkpoint)? != std::cmp::Ordering::Equal {
                    break;
                }
                end += 1;
            }
            if evidence.len() == index.groups() {
                let actual =
                    super::super::checked_entry_count::checked_increment(index.groups(), memory)?;
                return Err(ResolutionAdmissionError::ConstraintSupportReplay {
                    expected: index.groups(),
                    actual,
                });
            }
            evidence.push(domain.copy_evidence(proof, &indices[start..end], checkpoint)?);
            if !evidence_slots.shrink(size_of::<S>() as u64) {
                return Err(ResolutionAdmissionError::ConstraintSlotAccounting);
            }
            start = end;
        }
        Ok(())
    }

    pub(in crate::arbitration) fn declarations(&self) -> &[S] {
        &self.declarations
    }
    pub(in crate::arbitration) fn evidence(&self) -> &[S] {
        &self.evidence
    }
}

impl<A: ResourceAdmission + ?Sized, S: precision_wire_model::WireValue>
    ScopedConstraintEvidence<'_, '_, A, S>
{
    pub(in crate::arbitration) fn wire_declarations(&self) -> &dyn precision_wire_model::WireValue {
        &self.declarations
    }
    pub(in crate::arbitration) fn wire_evidence(&self) -> &dyn precision_wire_model::WireValue {
        &self.evidence
    }
}

fn contradicted<'memory, 'resources, A, E, D>(
    domain: &D,
    declaration: usize,
    indices: &[usize],
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<bool, ResolutionAdmissionError<E>>
where
    A: ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
    D: ConstraintEvidenceDomain<'memory, 'resources, A, E>,
{
    for &position in indices {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let proof = domain
            .proof(position)
            .ok_or_else(|| domain.missing_evidence())?;
        if domain.contradicts(proof, declaration, checkpoint)? {
            return Ok(true);
        }
    }
    Ok(false)
}
