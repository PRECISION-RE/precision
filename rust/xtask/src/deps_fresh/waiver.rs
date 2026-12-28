use semver::Version;
use serde::Deserialize;

use super::finding_cause::FindingCause;
use super::freshness_finding::FreshnessFinding;

/// Accepted block of an upgrade: the crate, the version in use, the newer version and the reason.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Waiver {
    /// Name of the crate whose upgrade is blocked.
    #[serde(rename = "crate")]
    pub crate_name: String,
    /// Version in use.
    pub in_use: Version,
    /// Newer version the upgrade is blocked from.
    pub newer: Version,
    /// Technical reason the upgrade is blocked.
    pub reason: String,
}

impl Waiver {
    /// Whether the waiver accepts exactly the held-back gap `finding` reports.
    ///
    /// A lock file that is not updated is never accepted.
    #[must_use]
    pub fn covers(&self, finding: &FreshnessFinding) -> bool {
        matches!(finding.cause, FindingCause::HeldBack { .. })
            && self.crate_name == finding.crate_name
            && self.in_use == finding.in_use
            && self.newer == finding.newest
    }
}
