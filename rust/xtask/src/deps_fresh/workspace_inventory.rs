use semver::Version;

use super::checked_package::CheckedPackage;

/// Packages the freshness gate checks and the compiler version the workspace declares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct WorkspaceInventory {
    /// Locked packages, then declared dependencies no member uses yet.
    pub(super) packages: Vec<CheckedPackage>,
    /// Lowest compiler version the members declare, `None` when a member declares none.
    pub(super) available_rust: Option<Version>,
}

impl WorkspaceInventory {
    /// Crates that are declared but not locked, which the registry cache holds only after a lookup.
    pub(super) fn unlocked_crates(&self) -> Vec<String> {
        self.packages
            .iter()
            .filter(|package| package.locked.is_none())
            .map(|package| package.name.clone())
            .collect()
    }
}
