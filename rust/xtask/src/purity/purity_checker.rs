use std::collections::BTreeSet;

use super::purity_violation::PurityViolation;
use super::resolved_package::ResolvedPackage;
use crate::deny::BannedCrate;

/// Banned crates present in the graph `packages` resolved for `target`.
pub(super) fn find_violations(
    target: &str,
    packages: &BTreeSet<ResolvedPackage>,
    banned_crates: &[BannedCrate],
) -> Vec<PurityViolation> {
    packages
        .iter()
        .filter_map(|package| {
            banned_crates
                .iter()
                .find(|banned| banned.name == package.name)
                .map(|banned| PurityViolation {
                    target: target.to_owned(),
                    package: package.clone(),
                    reason: banned.reason.clone(),
                })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use semver::Version;

    use super::find_violations;
    use crate::deny::BannedCrate;
    use crate::purity::ResolvedPackage;

    const TARGET: &str = "x86_64-pc-windows-msvc";

    fn package(name: &str, version: &str) -> ResolvedPackage {
        ResolvedPackage {
            name: name.to_owned(),
            version: Version::parse(version).unwrap(),
        }
    }

    fn banned(name: &str, reason: &str) -> BannedCrate {
        BannedCrate {
            name: name.to_owned(),
            reason: reason.to_owned(),
        }
    }

    #[test]
    fn a_graph_containing_a_banned_crate_fails_with_the_crate_and_its_reason() {
        let graph = BTreeSet::from([package("serde", "1.0.229"), package("cc", "1.2.0")]);
        let violations = find_violations(TARGET, &graph, &[banned("cc", "compiles C")]);
        assert_eq!(violations.len(), 1);
        assert_eq!(violations[0].package, package("cc", "1.2.0"));
        assert_eq!(violations[0].target, TARGET);
        assert_eq!(violations[0].reason, "compiles C");
    }

    #[test]
    fn a_graph_without_a_banned_crate_passes() {
        let graph = BTreeSet::from([package("serde", "1.0.229"), package("bon", "3.10.2")]);
        let violations = find_violations(TARGET, &graph, &[banned("cc", "compiles C")]);
        assert_eq!(violations, []);
    }

    #[test]
    fn every_version_of_a_banned_crate_is_reported() {
        let graph = BTreeSet::from([package("ring", "0.16.20"), package("ring", "0.17.14")]);
        let violations = find_violations(TARGET, &graph, &[banned("ring", "compiles C")]);
        assert_eq!(violations.len(), 2);
    }

    #[test]
    fn a_crate_whose_name_only_contains_a_banned_name_passes() {
        let graph = BTreeSet::from([package("cc-rules", "1.0.0"), package("zstd", "0.14.0")]);
        let violations = find_violations(TARGET, &graph, &[banned("cc", "compiles C")]);
        assert_eq!(violations, []);
    }
}
