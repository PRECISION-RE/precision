use std::collections::BTreeSet;
use std::fmt;

use semver::Version;

use super::checked_package::CheckedPackage;
use super::error::DepsFreshError;
use super::finding_cause::FindingCause;
use super::freshness_finding::FreshnessFinding;
use super::held_back_listing::HeldBackListing;
use super::package_verdict::{PackageVerdict, assess_package};
use super::registry_index::RegistryIndex;
use super::waived_finding::WaivedFinding;
use super::waiver::Waiver;
use super::waiver_register::WaiverRegister;

/// Outcome of the freshness gate over the packages of the workspace graph and its declarations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreshnessReport {
    checked: usize,
    outdated: Vec<FreshnessFinding>,
    waived: Vec<WaivedFinding>,
    held_back: Vec<HeldBackListing>,
    unused_waivers: Vec<Waiver>,
}

impl FreshnessReport {
    /// Report of `packages` compared with the versions `index` offers.
    ///
    /// A package fails when the lock file keeps a version below the highest one its requirements admit.
    /// A direct dependency below the newest non-yanked version, pre-releases included, fails too,
    /// unless a waiver covers exactly that gap. A transitive package that its dependents hold below
    /// the newest version is listed with the blocking requirement and never fails the gate.
    /// A waiver that covers no gap is reported as unused.
    ///
    /// # Errors
    ///
    /// [`DepsFreshError`] when `index` cannot answer for a package or a declaration admits no version.
    pub fn assess(
        packages: &[CheckedPackage],
        index: &impl RegistryIndex,
        available_rust: Option<&Version>,
        waivers: &WaiverRegister,
    ) -> Result<Self, DepsFreshError> {
        let mut outdated = Vec::new();
        let mut waived = Vec::new();
        let mut held_back = Vec::new();
        let mut used_waivers = BTreeSet::new();
        for package in packages {
            let versions = index.live_versions(&package.name)?;
            match assess_package(package, &versions, available_rust)? {
                PackageVerdict::Fresh => {}
                PackageVerdict::Listing(listing) => held_back.push(listing),
                PackageVerdict::Finding(finding) => {
                    let covering = match finding.cause {
                        FindingCause::HeldBack { .. } => waivers.covering(&finding),
                        FindingCause::LockNotUpdated { .. } => None,
                    };
                    match covering {
                        Some((position, covering)) => {
                            used_waivers.insert(position);
                            waived.push(WaivedFinding {
                                finding,
                                reason: covering.reason.clone(),
                            });
                        }
                        None => outdated.push(finding),
                    }
                }
            }
        }
        let unused_waivers = waivers
            .waivers()
            .iter()
            .enumerate()
            .filter(|(position, _)| !used_waivers.contains(position))
            .map(|(_, waiver)| waiver.clone())
            .collect();
        Ok(Self {
            checked: packages.len(),
            outdated,
            waived,
            held_back,
            unused_waivers,
        })
    }

    /// Whether no package fails and no waiver is unused.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.outdated.is_empty() && self.unused_waivers.is_empty()
    }

    /// Packages that fail the gate.
    #[must_use]
    pub fn outdated(&self) -> &[FreshnessFinding] {
        &self.outdated
    }

    /// Direct dependencies below the newest version that a waiver accepts.
    #[must_use]
    pub fn waived(&self) -> &[WaivedFinding] {
        &self.waived
    }

    /// Transitive packages held below the newest version by their dependents.
    #[must_use]
    pub fn held_back(&self) -> &[HeldBackListing] {
        &self.held_back
    }

    /// Waivers that cover no gap.
    #[must_use]
    pub fn unused_waivers(&self) -> &[Waiver] {
        &self.unused_waivers
    }
}

impl fmt::Display for FreshnessReport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(formatter, "deps-fresh: {} packages checked", self.checked)?;
        for listing in &self.held_back {
            writeln!(formatter, "deps-fresh: transitive: {listing}")?;
        }
        for waived in &self.waived {
            writeln!(
                formatter,
                "deps-fresh: waived: {}: {}",
                waived.finding, waived.reason
            )?;
        }
        for finding in &self.outdated {
            writeln!(formatter, "deps-fresh: FAILED: {finding}")?;
        }
        for waiver in &self.unused_waivers {
            writeln!(
                formatter,
                "deps-fresh: FAILED: the waiver for {} {} to {} covers no gap",
                waiver.crate_name, waiver.in_use, waiver.newer
            )?;
        }
        if self.passed() {
            writeln!(
                formatter,
                "deps-fresh: ok, {} blocked upgrades waived, {} transitive packages held back",
                self.waived.len(),
                self.held_back.len()
            )
        } else {
            writeln!(
                formatter,
                "deps-fresh: FAILED, {} outdated, {} unused waivers",
                self.outdated.len(),
                self.unused_waivers.len()
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::Path;

    use semver::{Version, VersionReq};

    use super::{FreshnessReport, WaiverRegister};
    use crate::deps_fresh::{
        CheckedPackage, DependentRequirement, DepsFreshError, RegistryIndex, RegistryVersion,
    };

    struct FixedIndex(HashMap<&'static str, Vec<&'static str>>);

    impl RegistryIndex for FixedIndex {
        fn live_versions(&self, crate_name: &str) -> Result<Vec<RegistryVersion>, DepsFreshError> {
            self.0
                .get(crate_name)
                .map(|versions| {
                    versions
                        .iter()
                        .map(|text| RegistryVersion {
                            version: Version::parse(text).unwrap(),
                            rust_version: None,
                        })
                        .collect()
                })
                .ok_or_else(|| DepsFreshError::NoLiveVersion {
                    crate_name: crate_name.to_owned(),
                })
        }
    }

    fn index(name: &'static str, versions: &[&'static str]) -> FixedIndex {
        FixedIndex(HashMap::from([(name, versions.to_vec())]))
    }

    fn package(
        name: &str,
        locked: Option<&str>,
        requirement: &str,
        is_direct: bool,
    ) -> CheckedPackage {
        CheckedPackage {
            name: name.to_owned(),
            locked: locked.map(|text| Version::parse(text).unwrap()),
            requirements: vec![DependentRequirement {
                dependent: "dependent 1.0.0".to_owned(),
                requirement: VersionReq::parse(requirement).unwrap(),
            }],
            is_direct,
        }
    }

    fn register(text: &str) -> WaiverRegister {
        WaiverRegister::parse(text, Path::new("waivers.toml")).unwrap()
    }

    const BUFFA_WAIVER: &str = r#"
[[waiver]]
crate = "buffa"
in_use = "0.9.2"
newer = "0.9.3"
reason = "lockstep with the validator generator"
"#;

    #[test]
    fn a_direct_dependency_locked_below_the_newest_version_fails() {
        let report = FreshnessReport::assess(
            &[package("serde", Some("1.0.229"), "1", true)],
            &index("serde", &["1.0.229", "1.0.230"]),
            None,
            &WaiverRegister::default(),
        )
        .unwrap();
        assert!(!report.passed());
        assert_eq!(report.outdated().len(), 1);
        assert!(report.to_string().contains("lock file is not updated"));
    }

    #[test]
    fn a_direct_dependency_held_back_by_a_pin_fails_and_names_the_requirement() {
        let report = FreshnessReport::assess(
            &[package("buffa", Some("0.9.2"), "=0.9.2", true)],
            &index("buffa", &["0.9.2", "0.9.3"]),
            None,
            &WaiverRegister::default(),
        )
        .unwrap();
        assert!(!report.passed());
        assert!(
            report
                .to_string()
                .contains("dependent 1.0.0 requires =0.9.2"),
            "{report}"
        );
    }

    #[test]
    fn a_waiver_with_its_reason_passes_and_is_listed_in_the_output() {
        let report = FreshnessReport::assess(
            &[package("buffa", Some("0.9.2"), "=0.9.2", true)],
            &index("buffa", &["0.9.2", "0.9.3"]),
            None,
            &register(BUFFA_WAIVER),
        )
        .unwrap();
        assert!(report.passed());
        assert_eq!(report.waived().len(), 1);
        let text = report.to_string();
        assert!(
            text.contains("waived: buffa 0.9.2 is behind 0.9.3")
                && text.contains("lockstep with the validator generator"),
            "{text}"
        );
    }

    #[test]
    fn a_waiver_never_hides_a_lock_file_that_is_not_updated() {
        let report = FreshnessReport::assess(
            &[package("buffa", Some("0.9.2"), "0.9", true)],
            &index("buffa", &["0.9.2", "0.9.3"]),
            None,
            &register(BUFFA_WAIVER),
        )
        .unwrap();
        assert!(!report.passed());
        assert_eq!(report.outdated().len(), 1);
        assert_eq!(report.unused_waivers().len(), 1);
    }

    #[test]
    fn a_waiver_for_another_newer_version_does_not_cover_the_gap() {
        let report = FreshnessReport::assess(
            &[package("buffa", Some("0.9.2"), "=0.9.2", true)],
            &index("buffa", &["0.9.2", "0.9.4"]),
            None,
            &register(BUFFA_WAIVER),
        )
        .unwrap();
        assert!(!report.passed());
        assert_eq!(report.outdated().len(), 1);
        assert_eq!(report.unused_waivers().len(), 1);
    }

    #[test]
    fn a_waiver_that_covers_no_gap_fails() {
        let report = FreshnessReport::assess(
            &[package("buffa", Some("0.9.2"), "=0.9.2", true)],
            &index("buffa", &["0.9.2"]),
            None,
            &register(BUFFA_WAIVER),
        )
        .unwrap();
        assert!(!report.passed());
        assert!(report.to_string().contains("covers no gap"));
    }

    #[test]
    fn a_transitive_package_held_back_by_its_dependent_is_listed_without_failing_or_a_waiver() {
        let report = FreshnessReport::assess(
            &[package("syn", Some("2.0.119"), "^2", false)],
            &index("syn", &["2.0.119", "3.0.6"]),
            None,
            &WaiverRegister::default(),
        )
        .unwrap();
        assert!(report.passed());
        assert_eq!(report.held_back().len(), 1);
        let text = report.to_string();
        assert!(
            text.contains(
                "transitive: syn 2.0.119 (newest 3.0.6) held back: dependent 1.0.0 requires ^2"
            ),
            "{text}"
        );
    }

    #[test]
    fn a_transitive_package_with_a_stale_lock_fails() {
        let report = FreshnessReport::assess(
            &[package("syn", Some("2.0.100"), "^2", false)],
            &index("syn", &["2.0.100", "2.0.119"]),
            None,
            &WaiverRegister::default(),
        )
        .unwrap();
        assert!(!report.passed());
    }

    #[test]
    fn a_declaration_excluding_the_newest_version_fails_even_when_no_member_uses_it() {
        let report = FreshnessReport::assess(
            &[package("tokio", None, "0.2", true)],
            &index("tokio", &["0.2.25", "1.53.2"]),
            None,
            &WaiverRegister::default(),
        )
        .unwrap();
        assert!(!report.passed());
        assert!(report.to_string().contains("tokio 0.2.25 is behind 1.53.2"));
    }

    #[test]
    fn a_registry_failure_is_returned_not_reported_as_a_pass() {
        let assessment = FreshnessReport::assess(
            &[package("serde", Some("1.0.229"), "1", true)],
            &FixedIndex(HashMap::new()),
            None,
            &WaiverRegister::default(),
        );
        assert!(matches!(
            assessment,
            Err(DepsFreshError::NoLiveVersion { .. })
        ));
    }

    #[test]
    fn every_package_counts_as_checked() {
        let report = FreshnessReport::assess(
            &[package("serde", Some("1.0.229"), "1", true)],
            &index("serde", &["1.0.229"]),
            None,
            &WaiverRegister::default(),
        )
        .unwrap();
        assert!(report.to_string().contains("1 packages checked"));
    }
}
