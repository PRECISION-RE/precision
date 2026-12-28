use std::collections::BTreeSet;

use super::resolved_package::ResolvedPackage;

/// Packages of the dependency graph resolved for one target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetGraph {
    /// Target triple the graph was resolved for.
    pub target: String,
    /// Distinct packages of the graph.
    pub packages: BTreeSet<ResolvedPackage>,
}
