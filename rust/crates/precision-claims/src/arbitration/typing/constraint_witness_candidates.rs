use std::cmp::Ordering;

use super::super::resolution_admission_error::ResolutionAdmissionError;

/// Checked contextual witnesses derived from declaration and evidence pairs.
pub(in crate::arbitration) trait ConstraintWitnessCandidates<E: std::error::Error + 'static> {
    type Witness;

    fn declaration_count(&self) -> usize;
    fn evidence_count(&self) -> usize;
    fn witness(
        &self,
        declaration: usize,
        evidence: usize,
        checkpoint: &mut dyn FnMut() -> Result<(), E>,
    ) -> Result<Option<Self::Witness>, ResolutionAdmissionError<E>>;
    fn compare(
        &self,
        left: &Self::Witness,
        right: &Self::Witness,
        checkpoint: &mut dyn FnMut() -> Result<(), E>,
    ) -> Result<Ordering, ResolutionAdmissionError<E>>;
}
