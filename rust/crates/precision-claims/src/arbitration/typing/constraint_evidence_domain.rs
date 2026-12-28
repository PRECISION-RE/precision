use std::cmp::Ordering;

use precision_resource_bounds::ResourceAdmission;

use super::super::resolution_admission_error::ResolutionAdmissionError;
use crate::ClaimId;

/// Checked access to one concrete constraint evidence domain.
pub(in crate::arbitration) trait ConstraintEvidenceDomain<
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
>
{
    type Proof: Copy;
    type Support;

    fn declaration_count(&self) -> usize;
    fn source_count(&self) -> usize;
    fn proof(&self, position: usize) -> Option<Self::Proof>;
    fn eligible(
        &self,
        position: usize,
        checkpoint: &mut dyn FnMut() -> Result<(), E>,
    ) -> Result<bool, ResolutionAdmissionError<E>>;
    fn compare(
        &self,
        left: Self::Proof,
        right: Self::Proof,
        checkpoint: &mut dyn FnMut() -> Result<(), E>,
    ) -> Result<Ordering, ResolutionAdmissionError<E>>;
    fn contradicts(
        &self,
        proof: Self::Proof,
        declaration: usize,
        checkpoint: &mut dyn FnMut() -> Result<(), E>,
    ) -> Result<bool, ResolutionAdmissionError<E>>;
    fn claim(&self, position: usize) -> ClaimId;
    fn missing_evidence(&self) -> ResolutionAdmissionError<E>;
    fn copy_declaration(
        &self,
        declaration: usize,
        checkpoint: &mut dyn FnMut() -> Result<(), E>,
    ) -> Result<Self::Support, ResolutionAdmissionError<E>>;
    fn copy_evidence(
        &self,
        proof: Self::Proof,
        positions: &[usize],
        checkpoint: &mut dyn FnMut() -> Result<(), E>,
    ) -> Result<Self::Support, ResolutionAdmissionError<E>>;
}
