use semver::Version;

use super::dependent_requirement::DependentRequirement;

/// Registry package the freshness gate checks, with the requirements that bind its version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedPackage {
    /// Name of the package on the registry.
    pub name: String,
    /// Version the lock file selected, `None` for a declared dependency no member uses yet.
    pub locked: Option<Version>,
    /// Requirements the dependents declare on the package.
    pub requirements: Vec<DependentRequirement>,
    /// Whether a workspace member, or the workspace table, declares the package itself.
    pub is_direct: bool,
}
