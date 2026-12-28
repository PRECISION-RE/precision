use std::cmp::Ordering;

use semver::Version;

use super::blocker::Blocker;
use super::checked_package::CheckedPackage;
use super::error::DepsFreshError;
use super::finding_cause::FindingCause;
use super::freshness_finding::FreshnessFinding;
use super::held_back_listing::HeldBackListing;
use super::registry_version::RegistryVersion;
use super::version_precedence::compare_precedence;

/// Verdict of the freshness gate on one package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PackageVerdict {
    /// The package is at the newest version, or at the highest one nothing excludes by rule.
    Fresh,
    /// The package is below the newest version and the gate fails on it.
    Finding(FreshnessFinding),
    /// A transitive package is held below the newest version by its dependents.
    Listing(HeldBackListing),
}

fn newest_of(versions: &[RegistryVersion]) -> Option<&RegistryVersion> {
    versions.iter().reduce(|best, version| {
        if compare_precedence(&best.version, &version.version).is_lt() {
            version
        } else {
            best
        }
    })
}

fn compatible_with(version: &RegistryVersion, available_rust: Option<&Version>) -> bool {
    match (&version.rust_version, available_rust) {
        (Some(required), Some(available)) => required <= available,
        _ => true,
    }
}

/// Verdict on `package` given the live `versions` of its crate and the compiler version
/// the workspace declares, `None` when it declares none.
///
/// # Errors
///
/// [`DepsFreshError::NoLiveVersion`] when the crate has no live version,
/// [`DepsFreshError::NoVersionAdmitted`] when an unlocked declaration admits none.
pub(super) fn assess_package(
    package: &CheckedPackage,
    versions: &[RegistryVersion],
    available_rust: Option<&Version>,
) -> Result<PackageVerdict, DepsFreshError> {
    let newest = newest_of(versions).ok_or_else(|| DepsFreshError::NoLiveVersion {
        crate_name: package.name.clone(),
    })?;
    let admitted: Vec<RegistryVersion> = versions
        .iter()
        .filter(|version| compatible_with(version, available_rust))
        .filter(|version| {
            package
                .requirements
                .iter()
                .all(|declared| declared.requirement.matches(&version.version))
        })
        .cloned()
        .collect();
    let candidate = newest_of(&admitted).map(|version| version.version.clone());
    let in_use = match (&package.locked, &candidate) {
        (Some(locked), _) => locked.clone(),
        (None, Some(candidate)) => candidate.clone(),
        (None, None) => {
            return Err(DepsFreshError::NoVersionAdmitted {
                crate_name: package.name.clone(),
            });
        }
    };
    if compare_precedence(&in_use, &newest.version) != Ordering::Less {
        return Ok(PackageVerdict::Fresh);
    }
    let finding = |cause| FreshnessFinding {
        crate_name: package.name.clone(),
        in_use: in_use.clone(),
        newest: newest.version.clone(),
        cause,
    };
    if let (Some(locked), Some(candidate)) = (&package.locked, candidate)
        && compare_precedence(locked, &candidate).is_lt()
    {
        return Ok(PackageVerdict::Finding(finding(
            FindingCause::LockNotUpdated { candidate },
        )));
    }
    let mut blockers: Vec<Blocker> = package
        .requirements
        .iter()
        .filter(|declared| !declared.requirement.matches(&newest.version))
        .cloned()
        .map(Blocker::Requirement)
        .collect();
    if let (Some(required), Some(available)) = (&newest.rust_version, available_rust)
        && required > available
    {
        blockers.push(Blocker::RustVersion {
            required: required.clone(),
            available: available.clone(),
        });
    }
    if package.is_direct {
        return Ok(PackageVerdict::Finding(finding(FindingCause::HeldBack {
            blockers,
        })));
    }
    Ok(PackageVerdict::Listing(HeldBackListing {
        crate_name: package.name.clone(),
        in_use,
        newest: newest.version.clone(),
        blockers,
    }))
}

#[cfg(test)]
mod tests {
    use semver::{Version, VersionReq};

    use super::{PackageVerdict, assess_package};
    use crate::deps_fresh::{
        Blocker, CheckedPackage, DependentRequirement, DepsFreshError, FindingCause,
        RegistryVersion,
    };

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    fn registry(texts: &[&str]) -> Vec<RegistryVersion> {
        texts
            .iter()
            .map(|text| RegistryVersion {
                version: version(text),
                rust_version: None,
            })
            .collect()
    }

    fn requirement(dependent: &str, text: &str) -> DependentRequirement {
        DependentRequirement {
            dependent: dependent.to_owned(),
            requirement: VersionReq::parse(text).unwrap(),
        }
    }

    fn package(
        locked: Option<&str>,
        requirements: Vec<DependentRequirement>,
        is_direct: bool,
    ) -> CheckedPackage {
        CheckedPackage {
            name: "example".to_owned(),
            locked: locked.map(version),
            requirements,
            is_direct,
        }
    }

    #[test]
    fn a_package_locked_at_the_newest_version_is_fresh() {
        let verdict = assess_package(
            &package(Some("1.2.0"), vec![requirement("member 0.0.0", "1")], true),
            &registry(&["1.0.0", "1.2.0"]),
            None,
        );
        assert_eq!(verdict.unwrap(), PackageVerdict::Fresh);
    }

    #[test]
    fn a_lock_below_a_version_every_requirement_admits_is_not_updated() {
        let verdict = assess_package(
            &package(Some("1.0.0"), vec![requirement("member 0.0.0", "1")], false),
            &registry(&["1.0.0", "1.1.0", "1.2.0"]),
            None,
        )
        .unwrap();
        let PackageVerdict::Finding(finding) = verdict else {
            panic!("a stale lock must fail")
        };
        assert_eq!(
            finding.cause,
            FindingCause::LockNotUpdated {
                candidate: version("1.2.0")
            }
        );
    }

    #[test]
    fn a_stale_lock_below_an_excluded_newest_version_still_fails() {
        let verdict = assess_package(
            &package(Some("1.0.0"), vec![requirement("member 0.0.0", "1")], true),
            &registry(&["1.0.0", "1.1.0", "2.0.0"]),
            None,
        )
        .unwrap();
        let PackageVerdict::Finding(finding) = verdict else {
            panic!("a stale lock must fail")
        };
        assert_eq!(
            finding.cause,
            FindingCause::LockNotUpdated {
                candidate: version("1.1.0")
            }
        );
        assert_eq!(finding.newest, version("2.0.0"));
    }

    #[test]
    fn a_direct_dependency_held_back_by_a_member_requirement_is_a_finding_naming_it() {
        let verdict = assess_package(
            &package(Some("1.1.0"), vec![requirement("member 0.0.0", "1")], true),
            &registry(&["1.0.0", "1.1.0", "2.0.0"]),
            None,
        )
        .unwrap();
        let PackageVerdict::Finding(finding) = verdict else {
            panic!("a direct hold-back must fail")
        };
        assert_eq!(
            finding.cause,
            FindingCause::HeldBack {
                blockers: vec![Blocker::Requirement(requirement("member 0.0.0", "1"))]
            }
        );
    }

    #[test]
    fn a_transitive_package_held_back_by_a_dependent_is_listed_with_that_dependent() {
        let verdict = assess_package(
            &package(
                Some("1.1.0"),
                vec![
                    requirement("parent 3.0.0", "^1"),
                    requirement("sibling 1.0.0", ">=1"),
                ],
                false,
            ),
            &registry(&["1.0.0", "1.1.0", "2.0.0"]),
            None,
        )
        .unwrap();
        let PackageVerdict::Listing(listing) = verdict else {
            panic!("a transitive hold-back is only listed")
        };
        assert_eq!(
            listing.blockers,
            vec![Blocker::Requirement(requirement("parent 3.0.0", "^1"))]
        );
        assert_eq!(listing.newest, version("2.0.0"));
    }

    #[test]
    fn a_pre_release_newer_than_the_stable_lock_counts_as_the_newest_version() {
        let verdict = assess_package(
            &package(
                Some("0.23.45"),
                vec![requirement("member 0.0.0", "0.23")],
                true,
            ),
            &registry(&["0.23.45", "0.24.0-dev.1"]),
            None,
        )
        .unwrap();
        assert!(matches!(verdict, PackageVerdict::Finding(_)));
    }

    #[test]
    fn a_declaration_no_member_uses_is_judged_at_the_version_it_would_lock() {
        let held = assess_package(
            &package(
                None,
                vec![requirement("[workspace.dependencies]", "1")],
                true,
            ),
            &registry(&["1.0.0", "1.4.0", "2.0.0"]),
            None,
        )
        .unwrap();
        let PackageVerdict::Finding(finding) = held else {
            panic!("an excluding declaration must fail")
        };
        assert_eq!(finding.in_use, version("1.4.0"));
        let admitting = assess_package(
            &package(
                None,
                vec![requirement("[workspace.dependencies]", "2")],
                true,
            ),
            &registry(&["1.0.0", "2.0.0"]),
            None,
        )
        .unwrap();
        assert_eq!(admitting, PackageVerdict::Fresh);
    }

    #[test]
    fn a_declaration_admitting_no_live_version_is_an_error() {
        let assessment = assess_package(
            &package(
                None,
                vec![requirement("[workspace.dependencies]", "9")],
                true,
            ),
            &registry(&["1.0.0"]),
            None,
        );
        assert!(matches!(
            assessment,
            Err(DepsFreshError::NoVersionAdmitted { .. })
        ));
    }

    #[test]
    fn a_version_needing_a_newer_compiler_is_not_a_candidate_for_the_lock() {
        let mut versions = registry(&["1.0.0", "1.1.0"]);
        versions[1].rust_version = Some(version("1.100.0"));
        let verdict = assess_package(
            &package(Some("1.0.0"), vec![requirement("member 0.0.0", "1")], true),
            &versions,
            Some(&version("1.99.0")),
        )
        .unwrap();
        let PackageVerdict::Finding(finding) = verdict else {
            panic!("the compiler hold-back must be reported")
        };
        assert_eq!(
            finding.cause,
            FindingCause::HeldBack {
                blockers: vec![Blocker::RustVersion {
                    required: version("1.100.0"),
                    available: version("1.99.0")
                }]
            }
        );
    }

    #[test]
    fn a_crate_with_no_live_version_is_an_error() {
        let assessment = assess_package(&package(Some("1.0.0"), vec![], true), &[], None);
        assert!(matches!(
            assessment,
            Err(DepsFreshError::NoLiveVersion { .. })
        ));
    }
}
