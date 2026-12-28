use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;
use thiserror::Error;

use crate::JournalError;
use crate::derived::storage::NamespaceUnverified;
use crate::derived::storage::editions::release::ReleaseError;
use crate::derived::storage::editions::staging::ImmutableStageError;
use crate::derived::storage::editions::staging::namespace::NamespacePreparationError;

/// Namespace source or role transition refusal before durable completion.
#[derive(Debug, Error)]
pub(in crate::derived::storage::editions) enum TransitionError {
    #[error("namespace role transition refused")]
    Source(#[from] JournalError),
    #[error("namespace candidate preparation refused")]
    Candidate(#[from] NamespacePreparationError),
    #[error("namespace source staging refused")]
    Staging(#[from] ImmutableStageError),
    #[error("namespace preceding source release refused")]
    Release(#[from] ReleaseError),
    #[error("namespace {namespace:?} has no observed source for a lifecycle change")]
    MissingObserved { namespace: NamespaceId },
    #[error("namespace {namespace:?} has no retained confirmed source with digest {digest}")]
    MissingConfirmed {
        namespace: NamespaceId,
        digest: InputIdentity,
    },
    #[error("namespace {namespace:?} cannot confirm an unaccepted production")]
    UnacceptedBaseline { namespace: NamespaceId },
    #[error("current namespace {namespace:?} does not confirm its observed production")]
    CurrentWithoutObservedBaseline { namespace: NamespaceId },
    #[error("namespace {namespace:?} marks its baseline unavailable but retains a confirmed role")]
    UnavailableWithConfirmed { namespace: NamespaceId },
    #[error("namespace {namespace:?} supplies a producing attestation without a new candidate")]
    AttestationWithoutCandidate { namespace: NamespaceId },
    #[error("namespace source could not be completely verified: {outcome:?}")]
    Unverified { outcome: NamespaceUnverified },
    #[error("logical control length {length} exceeds the backend address space")]
    ControlLength { length: u64 },
    #[error("candidate production {location:?} already exists without a preceding role")]
    UnownedCandidate {
        location: crate::derived::storage::editions::location::EditionLocation,
    },
    #[error("namespace staging changed its prepared physical row figures")]
    RowChanges {
        expected: crate::derived::accounting::RowDiff,
        actual: crate::derived::accounting::RowDiff,
    },
}

impl TransitionError {
    pub(in crate::derived::storage::editions) fn into_journal(self) -> JournalError {
        use crate::derived::storage::editions::candidate_items::CandidateItemsError;
        use crate::derived::storage::editions::prepared_production::PreparedProductionError;

        match self {
            Self::Source(cause)
            | Self::Candidate(
                NamespacePreparationError::Source(cause)
                | NamespacePreparationError::Items(CandidateItemsError::Source(cause)),
            )
            | Self::Staging(ImmutableStageError::Source(cause))
            | Self::Release(ReleaseError::Source(cause)) => cause,
            Self::Candidate(NamespacePreparationError::Production(
                PreparedProductionError::Source(cause),
            )) => cause.into(),
            Self::Unverified { outcome } => {
                crate::DerivedError::NamespaceUnverified { outcome }.into()
            }
            cause => crate::derived::storage::stored_row::row_failure(cause).into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::derived::storage::editions::candidate_items::CandidateItemsError;
    use precision_pass_host::PassStop;

    fn deadline() -> JournalError {
        JournalError::Derived(crate::DerivedError::Graph(PassStop::DeadlineReached))
    }

    #[test]
    fn original_deadline_stays_the_journal_cause_through_each_transition_source() {
        let failures = [
            TransitionError::Source(deadline()),
            TransitionError::Candidate(NamespacePreparationError::Source(deadline())),
            TransitionError::Candidate(NamespacePreparationError::Items(
                CandidateItemsError::Source(deadline()),
            )),
            TransitionError::Staging(ImmutableStageError::Source(deadline())),
            TransitionError::Release(ReleaseError::Source(deadline())),
        ];
        for failure in failures {
            assert!(matches!(
                failure.into_journal(),
                JournalError::Derived(crate::DerivedError::Graph(PassStop::DeadlineReached))
            ));
        }
    }
}
