use std::collections::BTreeSet;

/// Crates one workspace member declares as direct dependencies, of any kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberDependencies {
    /// Name of the workspace member.
    pub member: String,
    /// Names of the crates it declares as dependencies.
    pub dependencies: BTreeSet<String>,
}
