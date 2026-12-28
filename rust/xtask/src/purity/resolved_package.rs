use std::fmt;

use semver::Version;

/// Package of a resolved dependency graph, by name and version.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ResolvedPackage {
    /// Name of the package.
    pub name: String,
    /// Version of the package.
    pub version: Version,
}

impl fmt::Display for ResolvedPackage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} {}", self.name, self.version)
    }
}
