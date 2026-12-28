use precision_project_format::EmissionError;
use thiserror::Error;

use crate::JournalError;

/// Canonical emission and original caller stops have independent provenance.
#[derive(Debug, Error)]
pub(crate) enum CanonicalEmissionError {
    /// Exact stop returned by the caller's original checkpoint.
    #[error("the caller stopped canonical storage emission")]
    Checkpoint(#[source] JournalError),
    /// Canonical projection or destination refused a fragment.
    #[error("canonical storage emission refused")]
    Emission(#[source] EmissionError),
}

impl CanonicalEmissionError {
    /// Preserves the original caller stop at the journal boundary.
    pub(crate) fn into_journal(self) -> JournalError {
        match self {
            Self::Checkpoint(cause) => cause,
            Self::Emission(cause) => JournalError::Emission(cause),
        }
    }
}
