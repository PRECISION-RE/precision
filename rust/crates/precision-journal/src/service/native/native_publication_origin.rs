use precision_binary_model::InputIdentity;

use super::NativeAnalysisInput;
use crate::service::journal_instance_id::JournalInstanceId;
use crate::{AnalysisRevision, JournalError, PublicationResources};

/// Inputs carried into the single durable native writer.
#[derive(Clone, Copy)]
pub(in crate::service) enum NativePublicationOrigin<'a> {
    Accepted(&'a NativeAnalysisInput<'a>),
    #[cfg(any(test, feature = "test-support"))]
    Fixture(AnalysisRevision),
}

impl NativePublicationOrigin<'_> {
    pub(in crate::service) fn validate(
        self,
        journal: JournalInstanceId,
        resources: &PublicationResources<'_>,
    ) -> Result<(), JournalError> {
        match self {
            Self::Accepted(input) => {
                if !input.snapshot().belongs_to(journal) {
                    return Err(JournalError::NativeSnapshotMismatch);
                }
                resources.validate_certificate_context(input.context())?;
                Ok(())
            }
            #[cfg(any(test, feature = "test-support"))]
            Self::Fixture(_) => Ok(()),
        }
    }

    pub(in crate::service) const fn revision(self) -> AnalysisRevision {
        match self {
            Self::Accepted(input) => input.snapshot().revision(),
            #[cfg(any(test, feature = "test-support"))]
            Self::Fixture(revision) => revision,
        }
    }

    pub(in crate::service) fn return_witness(self) -> InputIdentity {
        match self {
            Self::Accepted(input) => input.return_witness(),
            #[cfg(any(test, feature = "test-support"))]
            Self::Fixture(_) => super::return_facts::empty_witness_for_fixtures(),
        }
    }
}
