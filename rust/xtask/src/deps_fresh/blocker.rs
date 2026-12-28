use std::fmt;

use semver::Version;

use super::dependent_requirement::DependentRequirement;

/// What keeps a package below the newest version its registry offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Blocker {
    /// A dependent's version requirement excludes the newest version.
    Requirement(DependentRequirement),
    /// The newest version needs a newer compiler than the workspace declares.
    RustVersion {
        /// Compiler version the newest version requires.
        required: Version,
        /// Compiler version the workspace declares.
        available: Version,
    },
}

impl fmt::Display for Blocker {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Requirement(requirement) => requirement.fmt(formatter),
            Self::RustVersion {
                required,
                available,
            } => {
                write!(
                    formatter,
                    "the newest version needs rust {required}, the workspace has {available}"
                )
            }
        }
    }
}
