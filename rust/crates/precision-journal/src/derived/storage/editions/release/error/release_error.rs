use thiserror::Error;

use super::super::RemovedRows;
use crate::JournalError;
use crate::derived::storage::NamespaceUnverified;
use crate::derived::storage::editions::identity::EditionIdentity;
use crate::derived::storage::editions::location::EditionLocation;

/// An explicit preceding source cannot be ordinarily removed.
#[derive(Debug, Error)]
pub(in crate::derived::storage::editions) enum ReleaseError {
    #[error("ordinary immutable source release refused")]
    Source(#[from] JournalError),
    #[error("source {location:?} remains the observed role")]
    StillObserved { location: EditionLocation },
    #[error("source {location:?} remains the confirmed role")]
    StillConfirmed { location: EditionLocation },
    #[error("source {location:?} is protected by its physical family")]
    Protected { location: EditionLocation },
    #[error("edition {edition:?} in namespace {:?} could not be completely verified before ordinary release", .outcome.namespace)]
    Unverified {
        edition: EditionIdentity,
        outcome: NamespaceUnverified,
    },
    #[error("source {location:?} released {actual} item/index bytes; expected {expected}")]
    PayloadBytes {
        location: EditionLocation,
        expected: u64,
        actual: u64,
    },
    #[error("source {location:?} has no producing envelope during release")]
    MissingProduction { location: EditionLocation },
    #[error("source {location:?} has no required producing attestation during release")]
    MissingAttestation { location: EditionLocation },
    #[error("source {location:?} release changed its prepared physical row figures")]
    RowChanges {
        location: EditionLocation,
        expected: RemovedRows,
        actual: RemovedRows,
    },
}

impl ReleaseError {
    pub(in crate::derived::storage::editions) fn into_journal(self) -> JournalError {
        match self {
            Self::Source(cause) => cause,
            cause => crate::derived::storage::stored_row::row_failure(cause).into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_deadline_remains_the_original_journal_cause() {
        let cause = JournalError::Derived(crate::DerivedError::Graph(
            precision_pass_host::PassStop::DeadlineReached,
        ));
        assert!(matches!(
            ReleaseError::Source(cause).into_journal(),
            JournalError::Derived(crate::DerivedError::Graph(
                precision_pass_host::PassStop::DeadlineReached
            ))
        ));
    }
}
