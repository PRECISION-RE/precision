use thiserror::Error;

/// Rejection of a name or an email address a commit cannot carry.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error(
    "a commit identity needs a name and an email address without line breaks or angle brackets"
)]
pub struct CommitIdentityError;
