use precision_resource_bounds::{MemoryReservation, ResourceAdmission};
use precision_types::ScopedIntegerTypeCheck;

use super::super::resolution_admission_error::ResolutionAdmissionError;
use super::constraint_witness_candidates::ConstraintWitnessCandidates;
use super::{ScopedDataTypeEvidenceSupports, ScopedTypeGraph};

/// Integer range witnesses from retained data type supports.
pub(in crate::arbitration) struct IntegerCheckCandidates<
    'domain,
    'claims,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    pub(in crate::arbitration) supports:
        &'domain ScopedDataTypeEvidenceSupports<'memory, 'resources, A>,
    pub(in crate::arbitration) graph: &'domain ScopedTypeGraph<'claims, 'memory, 'resources, A>,
}

impl<'memory, 'resources, A, E> ConstraintWitnessCandidates<E>
    for IntegerCheckCandidates<'_, '_, 'memory, 'resources, A>
where
    A: ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    type Witness = ScopedIntegerTypeCheck<MemoryReservation<'memory, 'resources, A>>;

    fn declaration_count(&self) -> usize {
        self.supports.declarations().len()
    }
    fn evidence_count(&self) -> usize {
        self.supports.evidence().len()
    }
    #[expect(
        clippy::indexing_slicing,
        reason = "both positions come from the counts above"
    )]
    fn witness(
        &self,
        declaration: usize,
        evidence: usize,
        checkpoint: &mut dyn FnMut() -> Result<(), E>,
    ) -> Result<Option<Self::Witness>, ResolutionAdmissionError<E>> {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let declaration = self.supports.declarations()[declaration]
            .assertion()
            .borrowed();
        let proof = self.supports.evidence()[evidence].assertion().borrowed();
        let (Some(value), Some(type_id)) =
            (proof.observed_integer(), declaration.referenced_type())
        else {
            return Ok(None);
        };
        if proof.fact_component() != declaration.fact_component() {
            return Ok(None);
        }
        let checked = self
            .graph
            .check_integer(value, type_id, &mut || checkpoint())?;
        if checked.violation().is_some() {
            Ok(Some(checked))
        } else {
            Ok(None)
        }
    }
    fn compare(
        &self,
        left: &Self::Witness,
        right: &Self::Witness,
        checkpoint: &mut dyn FnMut() -> Result<(), E>,
    ) -> Result<std::cmp::Ordering, ResolutionAdmissionError<E>> {
        left.compare_checked(right, &mut || checkpoint())
            .map_err(ResolutionAdmissionError::Stopped)
    }
}
