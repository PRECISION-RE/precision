use std::fmt;

use semver::Version;

use super::finding_cause::FindingCause;

/// Declared dependency below the newest version its registry offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreshnessFinding {
    /// Name of the crate.
    pub crate_name: String,
    /// Version in use: the locked version, or the one the declaration would lock.
    pub in_use: Version,
    /// Newest version that is not yanked, pre-releases included.
    pub newest: Version,
    /// Why the package is below the newest version.
    pub cause: FindingCause,
}

impl fmt::Display for FreshnessFinding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{} {} is behind {}",
            self.crate_name, self.in_use, self.newest
        )?;
        match &self.cause {
            FindingCause::LockNotUpdated { candidate } => {
                write!(
                    formatter,
                    ": the lock file is not updated, the requirements admit {candidate}"
                )
            }
            FindingCause::HeldBack { blockers } => {
                let reasons: Vec<String> = blockers.iter().map(ToString::to_string).collect();
                write!(formatter, ": held back, {}", reasons.join("; "))
            }
        }
    }
}
