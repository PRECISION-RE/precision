use precision_resource_bounds::{MemoryReservation, ResourceAdmission};
use precision_types::{ScopedTypeComparison, TypeRelation};

use super::super::resolution_admission_error::ResolutionAdmissionError;
use super::ScopedTypeGraph;
use super::constraint_type_pairs::ConstraintTypePairs;
use super::constraint_witness_candidates::ConstraintWitnessCandidates;

/// Contextual comparisons for the two retained support families.
pub(in crate::arbitration) struct TypeComparisonCandidates<
    'domain,
    'claims,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
    P,
> {
    pub(in crate::arbitration) supports: &'domain P,
    pub(in crate::arbitration) graph: &'domain ScopedTypeGraph<'claims, 'memory, 'resources, A>,
}

impl<'memory, 'resources, A, E, P> ConstraintWitnessCandidates<E>
    for TypeComparisonCandidates<'_, '_, 'memory, 'resources, A, P>
where
    A: ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
    P: ConstraintTypePairs,
{
    type Witness = ScopedTypeComparison<MemoryReservation<'memory, 'resources, A>>;

    fn declaration_count(&self) -> usize {
        self.supports.declaration_count()
    }
    fn evidence_count(&self) -> usize {
        self.supports.evidence_count()
    }
    fn witness(
        &self,
        declaration: usize,
        evidence: usize,
        checkpoint: &mut dyn FnMut() -> Result<(), E>,
    ) -> Result<Option<Self::Witness>, ResolutionAdmissionError<E>> {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let (Some(left), Some(right)) = (
            self.supports.evidence_type(evidence),
            self.supports.declaration_type(declaration),
        ) else {
            return Ok(None);
        };
        let comparison = self.graph.compare(left, right, &mut || checkpoint())?;
        if matches!(
            comparison.comparison().relation(),
            TypeRelation::Incompatible { .. }
        ) {
            Ok(Some(comparison))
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
        left.comparison()
            .compare_checked(right.comparison(), &mut || checkpoint())
            .map_err(ResolutionAdmissionError::Stopped)
    }
}
