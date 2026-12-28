use precision_resource_bounds::{MemoryReservation, ResourceAdmission};

use super::super::assessed_group::AssessedGroup;
use super::super::conflict_category::ConflictCategory;
use super::super::conflict_id::ConflictId;
#[cfg(test)]
use super::super::conflict_outcome::ConflictOutcome;
use super::super::resolution_admission_error::ResolutionAdmissionError;
use super::super::scalar_value::ScalarValue;
use super::super::scoped_fixed_scalar::ScopedFixedScalar;
use super::{
    ScopedConstraintComparisons, ScopedConstraintDefinitions, ScopedConstraintParticipants,
    ScopedPrototypeEvidenceSupports, ScopedTypeGraph,
};
#[cfg(test)]
use crate::ClaimId;
use crate::{FactKey, PrototypeAssertion};

/// Prototype constraint with complete original evidence and participant ownership.
pub(in crate::arbitration) struct ScopedPrototypeConflict<
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    id: ConflictId,
    fact: FactKey,
    participants: ScopedConstraintParticipants<'memory, 'resources, A>,
    supports: ScopedPrototypeEvidenceSupports<'memory, 'resources, A>,
    comparisons: ScopedConstraintComparisons<'memory, 'resources, A>,
    definitions: ScopedConstraintDefinitions<'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized> std::fmt::Debug for ScopedPrototypeConflict<'_, '_, A> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScopedPrototypeConflict")
            .finish_non_exhaustive()
    }
}

impl<A: ResourceAdmission + ?Sized> precision_wire_model::WireValue
    for ScopedPrototypeConflict<'_, '_, A>
{
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        let comparisons = self.comparisons.wire_view();
        let constraint = super::super::error::ConstraintViolationProjection::PrototypeEvidence {
            declarations: self.supports.wire_declarations(),
            evidence: self.supports.wire_evidence(),
            comparisons: (!self.comparisons.comparisons().is_empty())
                .then_some(&comparisons as &dyn precision_wire_model::WireValue),
            definitions: (!self.definitions.properties().is_empty())
                .then_some(self.definitions.wire_properties()),
        };
        let projection = super::super::conflict_projection::ConflictProjection {
            id: self.id,
            fact: self.fact,
            category: ConflictCategory::ConstraintViolation,
            outcome: self.participants.outcome(),
            claims: self.participants.wire_claims(),
            constraint: Some(&constraint),
            member: None,
        };
        precision_wire_model::WireValue::visit_root(&projection, visitor)
    }
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedPrototypeConflict<'memory, 'resources, A>
{
    /// Retains the full constraint and exact sorted participant identities.
    pub(in crate::arbitration) fn from_supports<E>(
        group: &AssessedGroup<'_, '_, 'memory, 'resources, A>,
        supports: ScopedPrototypeEvidenceSupports<'memory, 'resources, A>,
        final_value: &ScopedFixedScalar<'_, 'memory, 'resources, A, PrototypeAssertion>,
        graph: &ScopedTypeGraph<'_, 'memory, 'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        let comparisons = ScopedConstraintComparisons::collect(&supports, graph, checkpoint)?;
        let definitions =
            ScopedConstraintDefinitions::collect(&comparisons, &[], graph, checkpoint)?;
        let memory = graph.memory();
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let frame_bytes = size_of::<Self>()
            - size_of::<ScopedPrototypeEvidenceSupports<'memory, 'resources, A>>()
            - size_of::<ScopedConstraintComparisons<'memory, 'resources, A>>()
            - size_of::<ScopedConstraintDefinitions<'memory, 'resources, A>>()
            - size_of::<ScopedConstraintParticipants<'memory, 'resources, A>>();
        let frame = memory
            .reserve(frame_bytes as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let chosen = match final_value.value() {
            ScalarValue::Resolved { support } => Some(support.claims()),
            ScalarValue::Absent | ScalarValue::Unresolved { .. } => None,
        };
        let source_counts = [
            supports.declarations().len(),
            supports.evidence().len(),
            definitions.properties().len(),
        ];
        let value_at = |index, cursor| {
            super::constraint_support_claims::claim_at(
                supports.declarations(),
                supports.evidence(),
                &definitions,
                index,
                cursor,
            )
        };
        let participants = ScopedConstraintParticipants::collect(
            chosen,
            source_counts,
            &value_at,
            memory,
            checkpoint,
        )?;
        let fact = group.fact();
        let hasher_frame = memory
            .reserve(size_of::<crate::claims::IdHasher>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let id = ConflictId::derive_checked(
            &fact,
            ConflictCategory::ConstraintViolation,
            participants.claims(),
            checkpoint,
        )
        .map_err(ResolutionAdmissionError::Stopped)?;
        drop(hasher_frame);
        Ok(Self {
            id,
            fact,
            participants,
            supports,
            comparisons,
            definitions,
            _frame: frame,
        })
    }

    #[cfg(test)]
    pub(in crate::arbitration) fn id(&self) -> ConflictId {
        self.id
    }
    #[cfg(test)]
    pub(in crate::arbitration) fn fact(&self) -> FactKey {
        self.fact
    }
    #[cfg(test)]
    pub(in crate::arbitration) fn outcome(&self) -> &ConflictOutcome {
        self.participants.outcome()
    }
    #[cfg(test)]
    pub(in crate::arbitration) fn claims(&self) -> &[ClaimId] {
        self.participants.claims()
    }
    #[cfg(test)]
    pub(in crate::arbitration) fn supports(
        &self,
    ) -> &ScopedPrototypeEvidenceSupports<'memory, 'resources, A> {
        &self.supports
    }
    #[cfg(test)]
    pub(in crate::arbitration) fn comparisons(
        &self,
    ) -> &ScopedConstraintComparisons<'memory, 'resources, A> {
        &self.comparisons
    }
    #[cfg(test)]
    pub(in crate::arbitration) fn definitions(
        &self,
    ) -> &ScopedConstraintDefinitions<'memory, 'resources, A> {
        &self.definitions
    }
}
