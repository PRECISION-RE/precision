use precision_resource_bounds::{MemoryReservation, ResourceAdmission};

use super::super::assessed_group::AssessedGroup;
use super::super::conflict_category::ConflictCategory;
use super::super::conflict_id::ConflictId;
#[cfg(test)]
use super::super::conflict_outcome::ConflictOutcome;
use super::super::resolution_admission_error::ResolutionAdmissionError;
use super::super::scoped_data_type_scalar::ScopedDataTypeScalar;
use super::super::scoped_scalar_value::ScopedScalarValue;
use super::{
    ScopedConstraintComparisons, ScopedConstraintDefinitions, ScopedConstraintParticipants,
    ScopedDataTypeEvidenceSupports, ScopedIntegerChecks, ScopedTypeGraph,
};
#[cfg(test)]
use crate::ClaimId;
use crate::FactKey;

/// Data type constraint with retained evidence and exact participant identities.
pub(in crate::arbitration) struct ScopedDataTypeConflict<
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    id: ConflictId,
    fact: FactKey,
    participants: ScopedConstraintParticipants<'memory, 'resources, A>,
    supports: ScopedDataTypeEvidenceSupports<'memory, 'resources, A>,
    comparisons: ScopedConstraintComparisons<'memory, 'resources, A>,
    integers: ScopedIntegerChecks<'memory, 'resources, A>,
    definitions: ScopedConstraintDefinitions<'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized> std::fmt::Debug for ScopedDataTypeConflict<'_, '_, A> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScopedDataTypeConflict")
            .finish_non_exhaustive()
    }
}

impl<A: ResourceAdmission + ?Sized> precision_wire_model::WireValue
    for ScopedDataTypeConflict<'_, '_, A>
{
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        let comparisons = self.comparisons.wire_view();
        let integers = self.integers.wire_view();
        let constraint = super::super::error::ConstraintViolationProjection::DataTypeEvidence {
            declarations: self.supports.wire_declarations(),
            evidence: self.supports.wire_evidence(),
            comparisons: (!self.comparisons.comparisons().is_empty())
                .then_some(&comparisons as &dyn precision_wire_model::WireValue),
            integers: (!self.integers.checks().is_empty())
                .then_some(&integers as &dyn precision_wire_model::WireValue),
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
    ScopedDataTypeConflict<'memory, 'resources, A>
{
    /// Retains the complete contextual constraint and its sorted participants.
    pub(in crate::arbitration) fn from_supports<E>(
        group: &AssessedGroup<'_, '_, 'memory, 'resources, A>,
        supports: ScopedDataTypeEvidenceSupports<'memory, 'resources, A>,
        final_value: &ScopedDataTypeScalar<'_, 'memory, 'resources, A>,
        graph: &ScopedTypeGraph<'_, 'memory, 'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        let comparisons = ScopedConstraintComparisons::collect(&supports, graph, checkpoint)?;
        let integers = ScopedIntegerChecks::collect(&supports, graph, checkpoint)?;
        let definitions = ScopedConstraintDefinitions::collect(
            &comparisons,
            integers.checks(),
            graph,
            checkpoint,
        )?;
        let memory = graph.memory();
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let frame_bytes = size_of::<Self>()
            - size_of::<ScopedDataTypeEvidenceSupports<'memory, 'resources, A>>()
            - size_of::<ScopedConstraintComparisons<'memory, 'resources, A>>()
            - size_of::<ScopedIntegerChecks<'memory, 'resources, A>>()
            - size_of::<ScopedConstraintDefinitions<'memory, 'resources, A>>()
            - size_of::<ScopedConstraintParticipants<'memory, 'resources, A>>();
        let frame = memory
            .reserve(frame_bytes as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let chosen = match final_value.value() {
            ScopedScalarValue::Resolved(support) => Some(support.claims()),
            ScopedScalarValue::Absent | ScopedScalarValue::Unresolved(_) => None,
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
        let hasher = memory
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
        drop(hasher);
        Ok(Self {
            id,
            fact,
            participants,
            supports,
            comparisons,
            integers,
            definitions,
            _frame: frame,
        })
    }

    #[cfg(test)]
    pub(in crate::arbitration) fn id(&self) -> ConflictId {
        self.id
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
    pub(in crate::arbitration) fn integers(&self) -> &ScopedIntegerChecks<'memory, 'resources, A> {
        &self.integers
    }
}
