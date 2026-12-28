//! One borrowed candidate and its owned multirow staging transaction.

#[cfg(test)]
mod commit_error;
mod physical;
mod prepare_error;
mod prepared;
mod stage;
#[cfg(test)]
mod staged;

#[cfg(test)]
pub(in crate::derived::storage::editions) use commit_error::StagedCommitError;
pub(in crate::derived::storage::editions) use prepare_error::NamespacePreparationError;
pub(in crate::derived::storage::editions) use prepared::PreparedNamespace;
#[cfg(test)]
pub(in crate::derived::storage::editions) use staged::StagedNamespace;

#[cfg(test)]
mod tests;
