//! Constants of the freshness gate.

/// Sparse index of crates.io, in the form cargo hashes to name its cache directory.
pub(super) const CRATES_IO_SPARSE_INDEX_URL: &str = "sparse+https://index.crates.io/";

/// Prefix of the source of a package fetched from a registry.
pub(super) const REGISTRY_SOURCE_PREFIX: &str = "registry+";

/// Name under which the requirements of `[workspace.dependencies]` are reported.
pub(super) const WORKSPACE_TABLE_LABEL: &str = "[workspace.dependencies]";
