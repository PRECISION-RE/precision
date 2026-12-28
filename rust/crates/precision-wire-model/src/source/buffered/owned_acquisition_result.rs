use std::marker::PhantomData;

use crate::{BufferedSourceError, Projection};

/// The completed acquisition borrowed from its source wrapper.
/// Governed callers retain admission for the outcome through its final use.
#[derive(Debug)]
pub struct OwnedAcquisitionResult<'owner> {
    outcome: Result<Projection, BufferedSourceError>,
    _owner: PhantomData<&'owner ()>,
}

impl OwnedAcquisitionResult<'_> {
    pub(super) fn new(outcome: Result<Projection, BufferedSourceError>) -> Self {
        Self {
            outcome,
            _owner: PhantomData,
        }
    }

    /// The original completed acquisition result.
    #[must_use]
    pub fn outcome(&self) -> &Result<Projection, BufferedSourceError> {
        &self.outcome
    }
}
