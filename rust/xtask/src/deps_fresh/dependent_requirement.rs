use std::fmt;

use semver::VersionReq;

/// Version requirement one dependent declares on a package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependentRequirement {
    /// Name and version of the dependent, or the table that declares the requirement.
    pub dependent: String,
    /// Requirement the dependent declares.
    pub requirement: VersionReq,
}

impl fmt::Display for DependentRequirement {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{} requires {}",
            self.dependent, self.requirement
        )
    }
}
