use std::fmt;

use super::resolved_package::ResolvedPackage;

/// Banned crate found in the dependency graph of a target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PurityViolation {
    /// Target triple whose graph holds the crate.
    pub target: String,
    /// Banned package found.
    pub package: ResolvedPackage,
    /// Why the policy bans the crate.
    pub reason: String,
}

impl fmt::Display for PurityViolation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "banned crate {} in the graph of {}: {}",
            self.package, self.target, self.reason
        )
    }
}
