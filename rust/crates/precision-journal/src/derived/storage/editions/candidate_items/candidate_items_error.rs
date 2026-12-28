use precision_claims::ClaimId;
use thiserror::Error;

use super::super::index_key::EditionIndexKeyError;
use crate::JournalError;

/// Candidate measurement refusal before any durable publication effects.
#[derive(Debug, Error)]
pub(in crate::derived::storage::editions) enum CandidateItemsError {
    /// Original resource, checkpoint, canonical emission or checked accounting refusal.
    #[error("candidate item measurement refused")]
    Source(#[from] JournalError),
    /// Physical claim rows require strictly increasing identities.
    #[error("candidate claim {current:?} does not follow {previous:?}")]
    ClaimOrder { previous: ClaimId, current: ClaimId },
    /// Actual identity encoding cannot form an element index key.
    #[error("candidate element index cannot be represented")]
    Index(#[from] EditionIndexKeyError),
    /// An actual item ordinal exceeds its physical key width.
    #[error("candidate item ordinal {index} cannot be represented")]
    Ordinal {
        index: usize,
        #[source]
        source: std::num::TryFromIntError,
    },
}
