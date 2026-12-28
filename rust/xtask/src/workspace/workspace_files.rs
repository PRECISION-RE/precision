use std::path::{Path, PathBuf};

use super::constants::{
    BASELINE_DIRECTORY_NAME, BASELINE_FILE_NAME, BINDINGS_REGISTER_FILE_NAME,
    CONTRACT_DIRECTORY_NAME, DENY_POLICY_FILE_NAME, MANIFEST_FILE_NAME, REPOSITORY_ROOT_RELATIVE,
    WAIVER_REGISTER_FILE_NAME,
};

/// Files of the Cargo workspace the gates read, located from its root directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceFiles {
    root: PathBuf,
}

impl WorkspaceFiles {
    /// Files of the workspace rooted at `root`.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Root directory of the workspace.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Workspace manifest.
    #[must_use]
    pub fn manifest(&self) -> PathBuf {
        self.root.join(MANIFEST_FILE_NAME)
    }

    /// Policy shared with `cargo deny`.
    #[must_use]
    pub fn deny_policy(&self) -> PathBuf {
        self.root.join(DENY_POLICY_FILE_NAME)
    }

    /// Register of accepted blocked upgrades.
    #[must_use]
    pub fn waiver_register(&self) -> PathBuf {
        self.root.join(WAIVER_REGISTER_FILE_NAME)
    }

    /// Register of the binding crates.
    #[must_use]
    pub fn bindings_register(&self) -> PathBuf {
        self.root.join(BINDINGS_REGISTER_FILE_NAME)
    }

    /// Directory of the contract sources, beside the workspace.
    #[must_use]
    pub fn contract_directory(&self) -> PathBuf {
        self.root
            .join(REPOSITORY_ROOT_RELATIVE)
            .join(CONTRACT_DIRECTORY_NAME)
    }

    /// File that holds the descriptor set of the last released contract.
    #[must_use]
    pub fn contract_baseline(&self) -> PathBuf {
        self.contract_directory()
            .join(BASELINE_DIRECTORY_NAME)
            .join(BASELINE_FILE_NAME)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::WorkspaceFiles;

    #[test]
    fn every_file_is_located_directly_under_the_root() {
        let files = WorkspaceFiles::new("workspace-root");
        assert_eq!(
            files.manifest(),
            Path::new("workspace-root").join("Cargo.toml")
        );
        assert_eq!(
            files.deny_policy(),
            Path::new("workspace-root").join("deny.toml")
        );
        assert_eq!(
            files.waiver_register(),
            Path::new("workspace-root").join("deps-fresh-waivers.toml")
        );
        assert_eq!(
            files.bindings_register(),
            Path::new("workspace-root").join("bindings-register.toml")
        );
        assert_eq!(
            files.contract_directory(),
            Path::new("workspace-root").join("..").join("proto")
        );
        assert_eq!(
            files.contract_baseline(),
            Path::new("workspace-root")
                .join("..")
                .join("proto")
                .join("compatibility-baseline")
                .join("precision-contract.binpb")
        );
    }
}
