use precision_resource_bounds::{MemoryReservation, ResourceAdmission};
use precision_types::ScopedTypeComparison;

use super::super::resolution_admission_error::ResolutionAdmissionError;
use super::ScopedTypeGraph;
use super::constraint_type_pairs::ConstraintTypePairs;
use super::scoped_constraint_witnesses::ScopedConstraintWitnesses;
use super::type_comparison_candidates::TypeComparisonCandidates;

/// Distinct contextual type comparisons under the original account.
pub(in crate::arbitration) struct ScopedConstraintComparisons<
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    comparisons: ScopedConstraintWitnesses<
        'memory,
        'resources,
        A,
        ScopedTypeComparison<MemoryReservation<'memory, 'resources, A>>,
    >,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedConstraintComparisons<'memory, 'resources, A>
{
    /// Retains each distinct incompatible comparison in semantic order.
    pub(in crate::arbitration) fn collect<E, P: ConstraintTypePairs>(
        supports: &P,
        graph: &ScopedTypeGraph<'_, 'memory, 'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let memory = graph.memory();
        let frame_bytes = size_of::<Self>()
            - size_of::<
                ScopedConstraintWitnesses<
                    'memory,
                    'resources,
                    A,
                    ScopedTypeComparison<MemoryReservation<'memory, 'resources, A>>,
                >,
            >();
        let frame = memory
            .reserve(frame_bytes as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let candidate_frame = memory
            .reserve(
                size_of::<TypeComparisonCandidates<'_, '_, 'memory, 'resources, A, P>>() as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let comparisons = {
            let candidates = TypeComparisonCandidates { supports, graph };
            ScopedConstraintWitnesses::collect(&candidates, memory, checkpoint)?
        };
        drop(candidate_frame);
        Ok(Self {
            comparisons,
            _frame: frame,
        })
    }

    pub(in crate::arbitration) fn comparisons(
        &self,
    ) -> &[ScopedTypeComparison<MemoryReservation<'memory, 'resources, A>>] {
        self.comparisons.witnesses()
    }

    pub(in crate::arbitration) fn wire_view(&self) -> impl precision_wire_model::WireValue + '_ {
        super::scoped_constraint_witness_sequence::ScopedConstraintWitnessSequence {
            witnesses: self.comparisons.witnesses(),
        }
    }
}
