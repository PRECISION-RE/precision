use std::io;
use std::path::PathBuf;

use semver::Version;
use thiserror::Error;

/// Failure reading the register of accepted blocked upgrades.
#[derive(Debug, Error)]
pub enum WaiverRegisterError {
    /// The register file could not be read.
    #[error("could not read the waiver register {}", path.display())]
    Read {
        /// File that was read.
        path: PathBuf,
        /// Operating-system error.
        #[source]
        source: io::Error,
    },
    /// The register file is not valid TOML of the expected shape.
    #[error("the waiver register {} is malformed", path.display())]
    Malformed {
        /// File that was parsed.
        path: PathBuf,
        /// Parse error.
        #[source]
        source: toml::de::Error,
    },
    /// A waiver gives no reason for the blocked upgrade.
    #[error("the waiver for {crate_name} {in_use} to {newer} gives no reason")]
    EmptyReason {
        /// Crate whose upgrade is blocked.
        crate_name: String,
        /// Version in use.
        in_use: Version,
        /// Newer version the upgrade is blocked from.
        newer: Version,
    },
    /// Two waivers cover the same gap.
    #[error("two waivers cover {crate_name} {in_use} to {newer}")]
    DuplicateWaiver {
        /// Crate whose upgrade is blocked.
        crate_name: String,
        /// Version in use.
        in_use: Version,
        /// Newer version the upgrade is blocked from.
        newer: Version,
    },
}
