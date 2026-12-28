//! Complete proposed immutable catalogue changes held through their caller's commit.

mod changed_namespaces;
mod error;
mod operation;
mod request;
mod write;

pub(crate) use request::CatalogWrite;
pub(crate) use write::{with_catalog_changes, with_catalog_changes_in};

#[cfg(test)]
mod tests;
