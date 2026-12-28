use semver::Version;

use super::blocker::Blocker;

/// Why a package is below the newest version its registry offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FindingCause {
    /// The lock file keeps an older version than the requirements admit.
    LockNotUpdated {
        /// Highest version every requirement admits.
        candidate: Version,
    },
    /// The requirements, or the compiler version, exclude the newest version.
    HeldBack {
        /// What excludes the newest version.
        blockers: Vec<Blocker>,
    },
}
