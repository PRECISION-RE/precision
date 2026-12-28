use precision_binary_model::InputIdentity;
use precision_resource_bounds::{ResourceAdmission, ScopedMemory};

use super::super::assessed_claim::AssessedClaim;
use super::super::resolution_admission_error::ResolutionAdmissionError;
use super::super::scoped_fixed_support::ScopedFixedSupport;
use super::constraint_evidence_domain::ConstraintEvidenceDomain;
use super::{ScopedTypeGraph, type_resolver};
use crate::{ClaimId, FactValue, PrototypeAssertion, ValueSupport};

/// Prototype evidence over the original declarations and assessed claims.
pub(in crate::arbitration) struct PrototypeEvidenceDomain<
    'domain,
    'claims,
    'graph_claims,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    pub(in crate::arbitration) declarations: &'domain [ValueSupport<PrototypeAssertion>],
    pub(in crate::arbitration) entries: &'domain [AssessedClaim<'claims>],
    pub(in crate::arbitration) analysed: &'domain [InputIdentity],
    pub(in crate::arbitration) graph:
        &'domain ScopedTypeGraph<'graph_claims, 'memory, 'resources, A>,
    pub(in crate::arbitration) memory: &'memory ScopedMemory<'resources, A>,
}

#[expect(
    clippy::indexing_slicing,
    reason = "positions come from the counts of this domain"
)]
impl<'claims, 'memory, 'resources, A, E> ConstraintEvidenceDomain<'memory, 'resources, A, E>
    for PrototypeEvidenceDomain<'_, 'claims, '_, 'memory, 'resources, A>
where
    A: ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    type Proof = &'claims PrototypeAssertion;
    type Support = ScopedFixedSupport<'memory, 'resources, A, PrototypeAssertion>;

    fn declaration_count(&self) -> usize {
        self.declarations.len()
    }
    fn source_count(&self) -> usize {
        self.entries.len()
    }
    fn proof(&self, position: usize) -> Option<Self::Proof> {
        match self.entries[position].claim.content().value() {
            FactValue::Prototype { assertion } => Some(assertion),
            _ => None,
        }
    }
    fn eligible(
        &self,
        position: usize,
        checkpoint: &mut dyn FnMut() -> Result<(), E>,
    ) -> Result<bool, ResolutionAdmissionError<E>> {
        type_resolver::eligible_evidence(&self.entries[position], true, self.analysed, &mut || {
            checkpoint()
        })
        .map_err(ResolutionAdmissionError::Stopped)
    }
    fn compare(
        &self,
        left: Self::Proof,
        right: Self::Proof,
        checkpoint: &mut dyn FnMut() -> Result<(), E>,
    ) -> Result<std::cmp::Ordering, ResolutionAdmissionError<E>> {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        Ok(left.cmp(right))
    }
    fn contradicts(
        &self,
        proof: Self::Proof,
        declaration: usize,
        checkpoint: &mut dyn FnMut() -> Result<(), E>,
    ) -> Result<bool, ResolutionAdmissionError<E>> {
        type_resolver::prototype_contradicts(
            proof,
            self.declarations[declaration].value(),
            self.graph,
            &mut || checkpoint(),
        )
    }
    fn claim(&self, position: usize) -> ClaimId {
        self.entries[position].claim.id()
    }
    fn missing_evidence(&self) -> ResolutionAdmissionError<E> {
        ResolutionAdmissionError::EmptyPrototypeEvidence
    }
    fn copy_declaration(
        &self,
        declaration: usize,
        checkpoint: &mut dyn FnMut() -> Result<(), E>,
    ) -> Result<Self::Support, ResolutionAdmissionError<E>> {
        let support = &self.declarations[declaration];
        ScopedFixedSupport::copy(
            *support.value(),
            support.claims().len(),
            support.claims().iter().copied(),
            self.memory,
            &mut || checkpoint(),
        )
    }
    fn copy_evidence(
        &self,
        proof: Self::Proof,
        positions: &[usize],
        checkpoint: &mut dyn FnMut() -> Result<(), E>,
    ) -> Result<Self::Support, ResolutionAdmissionError<E>> {
        ScopedFixedSupport::copy(
            *proof,
            positions.len(),
            positions
                .iter()
                .map(|&position| self.entries[position].claim.id()),
            self.memory,
            &mut || checkpoint(),
        )
    }
}
