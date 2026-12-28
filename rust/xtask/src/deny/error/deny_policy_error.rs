use std::io;
use std::path::PathBuf;

use thiserror::Error;

/// Failure reading the policy shared with `cargo deny`.
#[derive(Debug, Error)]
pub enum DenyPolicyError {
    /// The policy file could not be read.
    #[error("could not read the deny policy {}", path.display())]
    Read {
        /// File that was read.
        path: PathBuf,
        /// Operating-system error.
        #[source]
        source: io::Error,
    },
    /// The policy file is not valid TOML of the expected shape.
    #[error("the deny policy {} is malformed", path.display())]
    Malformed {
        /// File that was parsed.
        path: PathBuf,
        /// Parse error.
        #[source]
        source: toml::de::Error,
    },
    /// The policy declares no target to resolve the graph for.
    #[error("the deny policy {} declares no graph target", path.display())]
    NoTargets {
        /// File that was parsed.
        path: PathBuf,
    },
}
