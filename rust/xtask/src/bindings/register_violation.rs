use std::fmt;

/// Workspace member that depends directly on a registered crate without being listed for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisterViolation {
    /// Registered crate the member depends on.
    pub binding: String,
    /// Workspace member that depends on it.
    pub member: String,
}

impl fmt::Display for RegisterViolation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{} depends directly on the registered binding crate {} without being listed for it",
            self.member, self.binding
        )
    }
}
