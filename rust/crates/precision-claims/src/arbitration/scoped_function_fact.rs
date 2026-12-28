use precision_resource_bounds::{MemoryReservation, ResourceAdmission};

#[cfg(test)]
use super::conflict::Conflict;
use super::resolution_admission_error::ResolutionAdmissionError;
use super::scoped_fact_conflict::ScopedFactConflict;
use super::scoped_function_scalar::ScopedFunctionScalar;
use crate::FactKey;

/// Function-body scalar and disagreement under their original account.
pub(super) struct ScopedFunctionFact<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized> {
    scalar: ScopedFunctionScalar<'claims, 'memory, 'resources, A>,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "gap: no production path reads the conflicts of the checked resolution yet; the parity tests do"
        )
    )]
    conflict: ScopedFactConflict<'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized> std::fmt::Debug for ScopedFunctionFact<'_, '_, '_, A> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScopedFunctionFact")
            .finish_non_exhaustive()
    }
}

impl<A: ResourceAdmission + ?Sized> precision_wire_model::WireValue
    for ScopedFunctionFact<'_, '_, '_, A>
{
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        let projection =
            super::effective_value_projection::EffectiveValueProjection::FunctionBoundaries(
                self.scalar.value(),
            );
        precision_wire_model::WireValue::visit_root(&projection, visitor)
    }
}

impl<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedFunctionFact<'claims, 'memory, 'resources, A>
{
    /// Constructs disagreement while retaining all copied function bodies.
    pub(super) fn from_scalar<E>(
        fact: FactKey,
        scalar: ScopedFunctionScalar<'claims, 'memory, 'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let memory = scalar.contest().claims.memory;
        let bytes = size_of::<Self>()
            - size_of::<ScopedFunctionScalar<'claims, 'memory, 'resources, A>>()
            - size_of::<ScopedFactConflict<'memory, 'resources, A>>();
        let frame = memory
            .reserve(bytes as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let conflict = ScopedFactConflict::from_contest(
            fact,
            None,
            scalar.contest(),
            &mut |left, right, checkpoint| left.compare_checked(right, checkpoint),
            checkpoint,
        )?;
        Ok(Self {
            scalar,
            conflict,
            _frame: frame,
        })
    }

    /// Scalar and standings while their original account remains live.
    pub(super) fn scalar(&self) -> &ScopedFunctionScalar<'claims, 'memory, 'resources, A> {
        &self.scalar
    }

    /// Optional conflict while its participants remain admitted.
    #[cfg(test)]
    pub(super) fn conflict(&self) -> Option<&Conflict> {
        self.conflict.conflict()
    }
}
