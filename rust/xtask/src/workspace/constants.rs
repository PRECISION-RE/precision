//! Names of the files the gates read at the workspace root.

/// Workspace manifest.
pub(super) const MANIFEST_FILE_NAME: &str = "Cargo.toml";

/// Policy of the build purity gate, shared with `cargo deny`.
pub(super) const DENY_POLICY_FILE_NAME: &str = "deny.toml";

/// Register of blocked upgrades accepted by the freshness gate.
pub(super) const WAIVER_REGISTER_FILE_NAME: &str = "rust/deps-fresh-waivers.toml";

/// Directory of the contract sources, from the repository root that holds the Cargo workspace.
pub(super) const CONTRACT_DIRECTORY_NAME: &str = "proto";

/// Directory, under the contract sources, of the baseline of the last released contract.
pub(super) const BASELINE_DIRECTORY_NAME: &str = "compatibility-baseline";

/// File, under the baseline directory, that holds the descriptor set of the last released contract.
pub(super) const BASELINE_FILE_NAME: &str = "precision-contract.binpb";

/// Register of the crates that bind an operating-system or foreign interface.
pub(super) const BINDINGS_REGISTER_FILE_NAME: &str = "rust/bindings-register.toml";
