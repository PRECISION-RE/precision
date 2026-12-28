use std::ffi::OsString;

use super::cargo_tree_output::parse_cargo_tree;
use super::constants::{COMPILED_EDGE_KINDS, TREE_PACKAGE_FORMAT};
use super::error::PurityError;
use super::purity_report::PurityReport;
use super::target_graph::TargetGraph;
use crate::cargo::CargoRunner;
use crate::deny::DenyPolicy;
use crate::workspace::WorkspaceFiles;

/// Resolves the compiled dependency graph of every target of the deny policy and checks it.
///
/// `cargo tree` answers which crates are really active; `cargo metadata` also lists
/// optional dependencies a feature leaves inactive, which would raise false violations.
#[derive(Debug)]
pub struct PurityProbe<'a> {
    files: &'a WorkspaceFiles,
    runner: &'a CargoRunner,
}

impl<'a> PurityProbe<'a> {
    /// Probe of the workspace described by `files`, resolving graphs through `runner`.
    #[must_use]
    pub const fn new(files: &'a WorkspaceFiles, runner: &'a CargoRunner) -> Self {
        Self { files, runner }
    }

    /// Checks the graph of every policy target for banned crates.
    ///
    /// # Errors
    ///
    /// [`PurityError`] when the policy cannot be read, cargo cannot resolve a graph,
    /// its output cannot be read or a graph is empty.
    pub fn run(&self) -> Result<PurityReport, PurityError> {
        let policy = DenyPolicy::read(&self.files.deny_policy())?;
        let graphs = policy
            .targets()
            .iter()
            .map(|target| self.resolve(target))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(PurityReport::assess(&graphs, policy.banned_crates()))
    }

    fn resolve(&self, target: &str) -> Result<TargetGraph, PurityError> {
        let output = self.runner.capture_stdout(&self.tree_arguments(target))?;
        let packages = parse_cargo_tree(&output)?;
        if packages.is_empty() {
            return Err(PurityError::EmptyGraph {
                target: target.to_owned(),
            });
        }
        Ok(TargetGraph {
            target: target.to_owned(),
            packages,
        })
    }

    fn tree_arguments(&self, target: &str) -> Vec<OsString> {
        let manifest = self.files.manifest();
        vec![
            OsString::from("tree"),
            OsString::from("--manifest-path"),
            manifest.into_os_string(),
            OsString::from("--locked"),
            OsString::from("--workspace"),
            OsString::from("--edges"),
            OsString::from(COMPILED_EDGE_KINDS),
            OsString::from("--target"),
            OsString::from(target),
            OsString::from("--prefix"),
            OsString::from("none"),
            OsString::from("--format"),
            OsString::from(TREE_PACKAGE_FORMAT),
        ]
    }
}
