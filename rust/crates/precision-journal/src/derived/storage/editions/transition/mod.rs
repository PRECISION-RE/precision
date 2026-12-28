//! Prepared namespace role changes, source staging and finite ordinary release.

pub(super) mod constants;
mod control_record;
mod error;
mod prepared;
mod request;

pub(super) use error::TransitionError;
pub(in crate::derived::storage) use prepared::PreparedNamespaceChange;
pub(in crate::derived::storage) use request::NamespaceChange;

#[cfg(test)]
mod tests;
