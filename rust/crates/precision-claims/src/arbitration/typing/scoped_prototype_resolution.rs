use precision_binary_model::InputIdentity;
use precision_resource_bounds::{MemoryReservation, ResourceAdmission};

use super::super::assessed_group::AssessedGroup;
#[cfg(test)]
use super::super::conflict::Conflict;
use super::super::resolution_admission_error::ResolutionAdmissionError;
use super::super::scoped_fixed_fact::ScopedFixedFact;
use super::{ScopedPrototypeConflict, ScopedPrototypeEvidenceSupports, ScopedTypeGraph};
use crate::PrototypeAssertion;

/// Prototype outcome with its retained ranking and constraint evidence.
pub(in crate::arbitration) struct ScopedPrototypeResolution<
    'claims,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    final_fact: ScopedFixedFact<'claims, 'memory, 'resources, A, PrototypeAssertion>,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "gap: no production path reads the conflicts of the checked resolution yet; the parity tests do"
        )
    )]
    constraint: Option<ScopedPrototypeConflict<'memory, 'resources, A>>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized> std::fmt::Debug for ScopedPrototypeResolution<'_, '_, '_, A> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScopedPrototypeResolution")
            .finish_non_exhaustive()
    }
}

impl<A: ResourceAdmission + ?Sized> precision_wire_model::WireValue
    for ScopedPrototypeResolution<'_, '_, '_, A>
{
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        let projection =
            super::super::effective_value_projection::EffectiveValueProjection::Prototype(
                self.final_fact.scalar().value(),
            );
        precision_wire_model::WireValue::visit_root(&projection, visitor)
    }
}

impl<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedPrototypeResolution<'claims, 'memory, 'resources, A>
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
        let original = group.original_prototype(checkpoint)?;
        let supports = ScopedPrototypeEvidenceSupports::collect(
            group,
            original.scalar(),
            analysed,
            graph,
            checkpoint,
        )?;
        let final_fact = group.constrained_prototype(analysed, graph, checkpoint)?;
        let constraint = match supports {
            Some(supports) => Some(ScopedPrototypeConflict::from_supports(
                group,
                supports,
                final_fact.scalar(),
                graph,
                checkpoint,
            )?),
            None => None,
        };
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let constraint_frame = if constraint.is_some() {
            size_of::<ScopedPrototypeConflict<'memory, 'resources, A>>()
        } else {
            0
        };
        let frame_bytes = size_of::<Self>()
            - size_of::<ScopedFixedFact<'claims, 'memory, 'resources, A, PrototypeAssertion>>()
            - constraint_frame;
        let frame = graph
            .memory()
            .reserve(frame_bytes as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        drop(original);
        Ok(Self {
            final_fact,
            constraint,
            _frame: frame,
        })
    }

    pub(in crate::arbitration) fn standings(
        &self,
    ) -> &super::super::claim_standings::ClaimStandings {
        self.final_fact.scalar().contest().standings()
    }
    #[cfg(test)]
    pub(in crate::arbitration) fn ranked_conflict(&self) -> Option<&Conflict> {
        self.final_fact.conflict()
    }
    #[cfg(test)]
    pub(in crate::arbitration) fn constraint(
        &self,
    ) -> Option<&ScopedPrototypeConflict<'memory, 'resources, A>> {
        self.constraint.as_ref()
    }
}
