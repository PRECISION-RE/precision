use precision_claims::NamespaceId;
use thiserror::Error;

use crate::JournalError;
use crate::derived::storage::editions::candidate_items::CandidateItemsError;
use crate::derived::storage::editions::prepared_production::PreparedProductionError;

/// Candidate, identity or original-account refusal before staging begins.
#[derive(Debug, Error)]
pub(in crate::derived::storage::editions) enum NamespacePreparationError {
    #[error("immutable namespace preparation refused")]
    Source(#[from] JournalError),
    #[error("immutable candidate item measurement refused")]
    Items(#[from] CandidateItemsError),
    #[error("immutable candidate producing metadata refused")]
    Production(#[from] PreparedProductionError),
    #[error("candidate namespace {actual:?} differs from its recipe namespace {expected:?}")]
    Namespace {
        expected: NamespaceId,
        actual: NamespaceId,
    },
}
