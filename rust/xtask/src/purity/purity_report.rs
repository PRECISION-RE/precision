use std::fmt;

use super::purity_checker::find_violations;
use super::purity_violation::PurityViolation;
use super::target_graph::TargetGraph;
use crate::deny::BannedCrate;

/// Outcome of the purity probe over the graphs of every target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PurityReport {
    package_counts: Vec<(String, usize)>,
    violations: Vec<PurityViolation>,
}

impl PurityReport {
    /// Report of `graphs` checked against `banned_crates`.
    #[must_use]
    pub fn assess(graphs: &[TargetGraph], banned_crates: &[BannedCrate]) -> Self {
        let package_counts = graphs
            .iter()
            .map(|graph| (graph.target.clone(), graph.packages.len()))
            .collect();
        let violations = graphs
            .iter()
            .flat_map(|graph| find_violations(&graph.target, &graph.packages, banned_crates))
            .collect();
        Self {
            package_counts,
            violations,
        }
    }

    /// Whether no graph holds a banned crate.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.violations.is_empty()
    }

    /// Banned crates found, over every target.
    #[must_use]
    pub fn violations(&self) -> &[PurityViolation] {
        &self.violations
    }
}

impl fmt::Display for PurityReport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (target, count) in &self.package_counts {
            writeln!(formatter, "purity: {target}: {count} packages resolved")?;
        }
        for violation in &self.violations {
            writeln!(formatter, "purity: FAILED: {violation}")?;
        }
        if self.passed() {
            writeln!(formatter, "purity: ok, no banned crate in any graph")
        } else {
            writeln!(
                formatter,
                "purity: FAILED, {} banned crates found",
                self.violations.len()
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use semver::Version;

    use super::PurityReport;
    use crate::deny::BannedCrate;
    use crate::purity::{ResolvedPackage, TargetGraph};

    fn graph(target: &str, packages: &[(&str, &str)]) -> TargetGraph {
        TargetGraph {
            target: target.to_owned(),
            packages: packages
                .iter()
                .map(|(name, version)| ResolvedPackage {
                    name: (*name).to_owned(),
                    version: Version::parse(version).unwrap(),
                })
                .collect::<BTreeSet<_>>(),
        }
    }

    fn banned_cc() -> Vec<BannedCrate> {
        vec![BannedCrate {
            name: "cc".to_owned(),
            reason: "compiles C".to_owned(),
        }]
    }

    #[test]
    fn a_fixture_graph_containing_cc_fails_the_probe() {
        let graphs = [
            graph("x86_64-pc-windows-msvc", &[("serde", "1.0.229")]),
            graph(
                "x86_64-unknown-linux-gnu",
                &[("serde", "1.0.229"), ("cc", "1.2.0")],
            ),
        ];
        let report = PurityReport::assess(&graphs, &banned_cc());
        assert!(!report.passed());
        assert_eq!(report.violations().len(), 1);
        assert_eq!(report.violations()[0].target, "x86_64-unknown-linux-gnu");
        assert!(report.to_string().contains("FAILED"));
    }

    #[test]
    fn graphs_without_a_banned_crate_pass_on_every_target() {
        let graphs = [
            graph("x86_64-pc-windows-msvc", &[("serde", "1.0.229")]),
            graph(
                "x86_64-unknown-linux-gnu",
                &[("serde", "1.0.229"), ("libc", "0.2.190")],
            ),
        ];
        let report = PurityReport::assess(&graphs, &banned_cc());
        assert!(report.passed());
        let text = report.to_string();
        assert!(
            text.contains("x86_64-pc-windows-msvc: 1 packages resolved"),
            "{text}"
        );
        assert!(
            text.contains("x86_64-unknown-linux-gnu: 2 packages resolved"),
            "{text}"
        );
        assert!(text.contains("purity: ok"), "{text}");
    }
}
