use precision_store::CommitError;
use thiserror::Error;

/// Completion callback refusal or the actual engine commit outcome.
#[derive(Debug, Error)]
pub(in crate::derived::storage::editions) enum StagedCommitError<E: std::error::Error + 'static> {
    #[error("staged namespace completion refused")]
    Completion(#[source] E),
    #[error("staged namespace commit failed")]
    Commit(#[source] CommitError),
}
