use precision_resource_bounds::{MemoryReservation, ResourceAdmission};

use super::assessed_claim::AssessedClaim;
#[cfg(test)]
use super::conflict::Conflict;
use super::resolution_admission_error::ResolutionAdmissionError;
use super::scoped_convention_common::ScopedConventionCommon;
use super::scoped_convention_proof::ScopedConventionProof;
use super::scoped_convention_scalar::ScopedConventionScalar;
use super::scoped_fact_conflict::ScopedFactConflict;
use crate::FactKey;

/// Effective convention supports, common storage and ranked disagreement.
pub(super) struct ScopedConventionSelection<
    'claims,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    scalar: ScopedConventionScalar<'claims, 'memory, 'resources, A>,
    common: Option<ScopedConventionCommon<'memory, 'resources, A>>,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "gap: no production path reads the conflicts of the checked resolution yet; the parity tests do"
        )
    )]
    conflict: ScopedFactConflict<'memory, 'resources, A>,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "gap: no production path reads the conflicts of the checked resolution yet; the parity tests do"
        )
    )]
    proof: Option<ScopedConventionProof<'memory, 'resources, A>>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized> std::fmt::Debug for ScopedConventionSelection<'_, '_, '_, A> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScopedConventionSelection")
            .finish_non_exhaustive()
    }
}

impl<A: ResourceAdmission + ?Sized> precision_wire_model::WireValue
    for ScopedConventionSelection<'_, '_, '_, A>
{
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        let projection =
            super::effective_value_projection::EffectiveValueProjection::CallingConvention {
                assertion: &self.scalar,
                common_storage: self
                    .common
                    .as_ref()
                    .map(|value| value as &dyn precision_wire_model::WireValue),
            };
        precision_wire_model::WireValue::visit_root(&projection, visitor)
    }
}

impl<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedConventionSelection<'claims, 'memory, 'resources, A>
{
    /// Builds the selected scalar and disagreement with their original grants.
    pub(super) fn from_scalar<E>(
        fact: FactKey,
        scalar: ScopedConventionScalar<'claims, 'memory, 'resources, A>,
        assessed: &[AssessedClaim<'claims>],
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let memory = scalar.contest().claims.memory;
        let conflict = ScopedFactConflict::from_contest(
            fact,
            None,
            scalar.contest(),
            &mut |left, right, checkpoint| left.compare_checked(right, &mut || checkpoint()),
            checkpoint,
        )?;
        let common = ScopedConventionCommon::from_scalar(&scalar, checkpoint)?;
        let proof = ScopedConventionProof::collect(fact, &scalar, assessed, checkpoint)?;
        let common_frame = if common.is_some() {
            size_of::<ScopedConventionCommon<'memory, 'resources, A>>()
        } else {
            0
        };
        let proof_frame = if proof.is_some() {
            size_of::<ScopedConventionProof<'memory, 'resources, A>>()
        } else {
            0
        };
        let frame_bytes = size_of::<Self>()
            - size_of::<ScopedConventionScalar<'claims, 'memory, 'resources, A>>()
            - size_of::<ScopedFactConflict<'memory, 'resources, A>>()
            - common_frame
            - proof_frame;
        let frame = memory
            .reserve(frame_bytes as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        Ok(Self {
            scalar,
            common,
            conflict,
            proof,
            _frame: frame,
        })
    }

    pub(super) fn scalar(&self) -> &ScopedConventionScalar<'claims, 'memory, 'resources, A> {
        &self.scalar
    }

    #[cfg(test)]
    pub(super) fn common(&self) -> Option<&ScopedConventionCommon<'memory, 'resources, A>> {
        self.common.as_ref()
    }

    #[cfg(test)]
    pub(super) fn conflict(&self) -> Option<&Conflict> {
        self.conflict.conflict()
    }

    #[cfg(test)]
    pub(super) fn proof(&self) -> Option<&ScopedConventionProof<'memory, 'resources, A>> {
        self.proof.as_ref()
    }
}
