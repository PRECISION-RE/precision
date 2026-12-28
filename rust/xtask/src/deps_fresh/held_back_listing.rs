use std::fmt;

use semver::Version;

use super::blocker::Blocker;

/// Transitive package held below the newest version by its dependents; listed, never failing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldBackListing {
    /// Name of the crate.
    pub crate_name: String,
    /// Version locked.
    pub in_use: Version,
    /// Newest version that is not yanked, pre-releases included.
    pub newest: Version,
    /// What excludes the newest version.
    pub blockers: Vec<Blocker>,
}

impl fmt::Display for HeldBackListing {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let reasons: Vec<String> = self.blockers.iter().map(ToString::to_string).collect();
        write!(
            formatter,
            "{} {} (newest {}) held back: {}",
            self.crate_name,
            self.in_use,
            self.newest,
            reasons.join("; ")
        )
    }
}
