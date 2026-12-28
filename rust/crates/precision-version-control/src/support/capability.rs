use std::fmt;

/// Something an implementation of version control can do, declared so that a missing capability is reported and
/// never faked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Capability {
    /// Writing checkpoint commits.
    Commit,
    /// Reading the history of the checkpoints with their attribution.
    History,
    /// Inspecting merge ancestry, bases, exact metadata, scoped trees and bounded historical files.
    MergeEvaluation,
    /// Telling which files of the project tree differ from the last checkpoint.
    Status,
    /// Running the commit hooks the user configured.
    Hooks,
    /// Signing commits through the user's configuration.
    Signing,
    /// Registering the semantic merge driver in the repository.
    MergeDriver,
    /// Pushing to a remote.
    Push,
    /// Fetching from a remote.
    Fetch,
}

impl Capability {
    /// Kebab-case name of the capability, stable across releases.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Commit => "commit",
            Self::History => "history",
            Self::MergeEvaluation => "merge-evaluation",
            Self::Status => "status",
            Self::Hooks => "hooks",
            Self::Signing => "signing",
            Self::MergeDriver => "merge-driver",
            Self::Push => "push",
            Self::Fetch => "fetch",
        }
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}
