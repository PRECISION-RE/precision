use precision_resource_bounds::{MemoryReservation, ResourceAdmission};
use precision_types::ScopedIntegerTypeCheck;

use super::super::resolution_admission_error::ResolutionAdmissionError;
use super::integer_check_candidates::IntegerCheckCandidates;
use super::scoped_constraint_witnesses::ScopedConstraintWitnesses;
use super::{ScopedDataTypeEvidenceSupports, ScopedTypeGraph};

/// Distinct contextual integer range checks under their original account.
pub(in crate::arbitration) struct ScopedIntegerChecks<
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    checks: ScopedConstraintWitnesses<
        'memory,
        'resources,
        A,
        ScopedIntegerTypeCheck<MemoryReservation<'memory, 'resources, A>>,
    >,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedIntegerChecks<'memory, 'resources, A>
{
    /// Retains every distinct violating check in semantic order.
    pub(in crate::arbitration) fn collect<E>(
        supports: &ScopedDataTypeEvidenceSupports<'memory, 'resources, A>,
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
                    ScopedIntegerTypeCheck<MemoryReservation<'memory, 'resources, A>>,
                >,
            >();
        let frame = memory
            .reserve(frame_bytes as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let candidate_frame = memory
            .reserve(size_of::<IntegerCheckCandidates<'_, '_, 'memory, 'resources, A>>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let checks = {
            let candidates = IntegerCheckCandidates { supports, graph };
            ScopedConstraintWitnesses::collect(&candidates, memory, checkpoint)?
        };
        drop(candidate_frame);
        Ok(Self {
            checks,
            _frame: frame,
        })
    }

    pub(in crate::arbitration) fn checks(
        &self,
    ) -> &[ScopedIntegerTypeCheck<MemoryReservation<'memory, 'resources, A>>] {
        self.checks.witnesses()
    }

    pub(in crate::arbitration) fn wire_view(&self) -> impl precision_wire_model::WireValue + '_ {
        super::scoped_constraint_witness_sequence::ScopedConstraintWitnessSequence {
            witnesses: self.checks.witnesses(),
        }
    }
}
