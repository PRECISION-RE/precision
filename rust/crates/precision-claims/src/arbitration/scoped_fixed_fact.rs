use precision_resource_bounds::{MemoryReservation, ResourceAdmission};

#[cfg(test)]
use super::conflict::Conflict;
use super::fixed_scalar::FixedScalar;
use super::resolution_admission_error::ResolutionAdmissionError;
use super::scoped_fact_conflict::ScopedFactConflict;
use super::scoped_fixed_scalar::ScopedFixedScalar;
use crate::FactKey;

/// Fixed scalar behavior and its optional disagreement under one original account.
pub(super) struct ScopedFixedFact<
    'claims,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
    T: FixedScalar,
> {
    scalar: ScopedFixedScalar<'claims, 'memory, 'resources, A, T>,
    conflict: ScopedFactConflict<'memory, 'resources, A>,
    frame: MemoryReservation<'memory, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized, T: FixedScalar> std::fmt::Debug
    for ScopedFixedFact<'_, '_, '_, A, T>
{
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScopedFixedFact")
            .finish_non_exhaustive()
    }
}

impl<A: ResourceAdmission + ?Sized> precision_wire_model::WireValue
    for ScopedFixedFact<'_, '_, '_, A, crate::ReturnBehavior>
{
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        let projection = super::effective_value_projection::EffectiveValueProjection::NoReturn(
            self.scalar.value(),
        );
        precision_wire_model::WireValue::visit_root(&projection, visitor)
    }
}

impl<A: ResourceAdmission + ?Sized> precision_wire_model::WireValue
    for ScopedFixedFact<'_, '_, '_, A, crate::SwitchLayout>
{
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        let projection = super::effective_value_projection::EffectiveValueProjection::SwitchLayout(
            self.scalar.value(),
        );
        precision_wire_model::WireValue::visit_root(&projection, visitor)
    }
}

impl<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized, T: FixedScalar>
    ScopedFixedFact<'claims, 'memory, 'resources, A, T>
{
    /// Constructs an optional disagreement without detaching scalar ownership.
    pub(super) fn from_scalar<E>(
        fact: FactKey,
        scalar: ScopedFixedScalar<'claims, 'memory, 'resources, A, T>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let memory = scalar.contest().claims.memory;
        let bytes = size_of::<Self>()
            - size_of::<ScopedFixedScalar<'claims, 'memory, 'resources, A, T>>()
            - size_of::<ScopedFactConflict<'memory, 'resources, A>>();
        let frame = memory
            .reserve(bytes as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let conflict = ScopedFactConflict::from_contest(
            fact,
            None,
            scalar.contest(),
            &mut |left, right, _| Ok(left.cmp(right)),
            checkpoint,
        )?;
        Ok(Self {
            scalar,
            conflict,
            frame,
        })
    }

    /// Scalar and standings while their original account remains live.
    pub(super) fn scalar(&self) -> &ScopedFixedScalar<'claims, 'memory, 'resources, A, T> {
        &self.scalar
    }

    /// Optional conflict while its participants remain admitted.
    #[cfg(test)]
    pub(super) fn conflict(&self) -> Option<&Conflict> {
        self.conflict.conflict()
    }

    /// Transfers inline residency to an already admitted enclosing owner.
    pub(super) fn retire_inline_frames(&mut self) {
        self.scalar.retire_inline_frames();
        self.conflict.retire_inline_frame();
        self.frame.release_all();
    }
}
