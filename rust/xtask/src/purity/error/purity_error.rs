use thiserror::Error;

use crate::cargo::CargoRunError;
use crate::deny::DenyPolicyError;

/// Failure probing the purity of the dependency graph.
#[derive(Debug, Error)]
pub enum PurityError {
    /// The deny policy could not be read.
    #[error("the deny policy could not be read")]
    Policy(#[from] DenyPolicyError),
    /// Cargo could not resolve the dependency graph.
    #[error("cargo could not resolve the dependency graph")]
    Cargo(#[from] CargoRunError),
    /// A line of `cargo tree` output is not a package.
    #[error("unrecognised `cargo tree` line: {line:?}")]
    UnrecognisedTreeLine {
        /// Start of the line.
        line: String,
    },
    /// The version of a package line is not a semantic version.
    #[error("invalid package version in `cargo tree` line {line:?}")]
    InvalidVersion {
        /// Start of the line.
        line: String,
        /// Parse error.
        #[source]
        source: semver::Error,
    },
    /// Cargo listed no package for a target, so nothing was probed.
    #[error("the dependency graph for target {target} lists no package")]
    EmptyGraph {
        /// Target triple the graph was resolved for.
        target: String,
    },
}
