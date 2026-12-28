use precision_binary_model::InputIdentity;
use precision_resource_bounds::{MemoryReservation, ResourceAdmission};

use super::super::assessed_group::AssessedGroup;
#[cfg(test)]
use super::super::conflict::Conflict;
use super::super::resolution_admission_error::ResolutionAdmissionError;
use super::super::scoped_data_type_scalar::ScopedDataTypeScalar;
use super::super::scoped_fact_conflict::ScopedFactConflict;
use super::{ScopedDataTypeConflict, ScopedDataTypeEvidenceSupports, ScopedTypeGraph};

/// Data type outcome with its ranking and contextual evidence.
pub(in crate::arbitration) struct ScopedDataTypeResolution<
    'claims,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    scalar: ScopedDataTypeScalar<'claims, 'memory, 'resources, A>,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "gap: no production path reads the conflicts of the checked resolution yet; the parity tests do"
        )
    )]
    ranked_conflict: ScopedFactConflict<'memory, 'resources, A>,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "gap: no production path reads the conflicts of the checked resolution yet; the parity tests do"
        )
    )]
    constraint: Option<ScopedDataTypeConflict<'memory, 'resources, A>>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized> std::fmt::Debug for ScopedDataTypeResolution<'_, '_, '_, A> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScopedDataTypeResolution")
            .finish_non_exhaustive()
    }
}

impl<A: ResourceAdmission + ?Sized> precision_wire_model::WireValue
    for ScopedDataTypeResolution<'_, '_, '_, A>
{
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        let projection =
            super::super::effective_value_projection::EffectiveValueProjection::DataType(
                &self.scalar,
            );
        precision_wire_model::WireValue::visit_root(&projection, visitor)
    }
}

impl<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedDataTypeResolution<'claims, 'memory, 'resources, A>
{
    /// Resolves ranking and retained contextual evidence under the original account.
    pub(in crate::arbitration) fn resolve<E>(
        group: &AssessedGroup<'_, 'claims, 'memory, 'resources, A>,
        analysed: &[InputIdentity],
        graph: &ScopedTypeGraph<'claims, 'memory, 'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        let original = group.original_data_type_scalar(checkpoint)?;
        let supports =
            ScopedDataTypeEvidenceSupports::collect(group, &original, analysed, graph, checkpoint)?;
        let scalar = group.constrained_data_type(analysed, graph, checkpoint)?;
        let ranked_conflict = ScopedFactConflict::from_contest(
            group.fact(),
            None,
            scalar.contest(),
            &mut |left, right, checkpoint| left.compare_checked(right, &mut || checkpoint()),
            checkpoint,
        )?;
        let constraint = match supports {
            Some(supports) => Some(ScopedDataTypeConflict::from_supports(
                group, supports, &scalar, graph, checkpoint,
            )?),
            None => None,
        };
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let constraint_frame = if constraint.is_some() {
            size_of::<ScopedDataTypeConflict<'memory, 'resources, A>>()
        } else {
            0
        };
        let frame_bytes = size_of::<Self>()
            - size_of::<ScopedDataTypeScalar<'claims, 'memory, 'resources, A>>()
            - size_of::<ScopedFactConflict<'memory, 'resources, A>>()
            - constraint_frame;
        let frame = graph
            .memory()
            .reserve(frame_bytes as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        drop(original);
        Ok(Self {
            scalar,
            ranked_conflict,
            constraint,
            _frame: frame,
        })
    }

    pub(in crate::arbitration) fn standings(
        &self,
    ) -> &super::super::claim_standings::ClaimStandings {
        self.scalar.contest().standings()
    }
    #[cfg(test)]
    pub(in crate::arbitration) fn ranked_conflict(&self) -> Option<&Conflict> {
        self.ranked_conflict.conflict()
    }
    #[cfg(test)]
    pub(in crate::arbitration) fn constraint(
        &self,
    ) -> Option<&ScopedDataTypeConflict<'memory, 'resources, A>> {
        self.constraint.as_ref()
    }
}
