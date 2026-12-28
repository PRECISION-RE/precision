use thiserror::Error;

use super::waiver_register_error::WaiverRegisterError;
use crate::cargo::CargoRunError;

/// Failure checking the freshness of the direct dependencies.
#[derive(Debug, Error)]
pub enum DepsFreshError {
    /// The waiver register could not be read.
    #[error("the waiver register could not be read")]
    Waivers(#[from] WaiverRegisterError),
    /// A cargo command failed.
    #[error("a cargo command failed")]
    Cargo(#[from] CargoRunError),
    /// The workspace metadata could not be read.
    #[error("the workspace metadata could not be read")]
    Metadata(#[from] cargo_metadata::Error),
    /// Cargo returned no resolved dependency graph.
    #[error("cargo returned no resolved dependency graph")]
    MissingResolve,
    /// The registry index could not be opened.
    #[error("the registry index could not be opened")]
    IndexOpen(#[source] precision_error_cause::Cause<Box<crates_index::Error>>),
    /// The cached registry index holds no entry for a crate.
    #[error("the cached registry index holds no readable entry for {crate_name}; refresh it")]
    IndexEntryMissing {
        /// Crate that was looked up.
        crate_name: String,
        /// Error of the index cache.
        #[source]
        source: precision_error_cause::Cause<Box<crates_index::Error>>,
    },
    /// The root manifest of the workspace could not be read.
    #[error("the workspace manifest {} could not be read", path.display())]
    ManifestRead {
        /// File that was read.
        path: std::path::PathBuf,
        /// Operating-system error.
        #[source]
        source: std::io::Error,
    },
    /// The root manifest of the workspace is not valid TOML.
    #[error("the workspace manifest {} is malformed", path.display())]
    ManifestMalformed {
        /// File that was parsed.
        path: std::path::PathBuf,
        /// Parse error.
        #[source]
        source: precision_error_cause::Cause<Box<toml::de::Error>>,
    },
    /// A declared requirement is not a valid version requirement.
    #[error("invalid version requirement {requirement:?} declared for {crate_name}")]
    InvalidDeclaredRequirement {
        /// Crate the requirement is declared for.
        crate_name: String,
        /// Requirement text.
        requirement: String,
        /// Parse error.
        #[source]
        source: semver::Error,
    },
    /// An index entry carries a version that is not a semantic version.
    #[error("the registry index lists {crate_name} at the invalid version {version:?}")]
    InvalidIndexVersion {
        /// Crate whose entry was read.
        crate_name: String,
        /// Version text of the entry.
        version: String,
        /// Parse error.
        #[source]
        source: semver::Error,
    },
    /// A declaration admits no version the registry offers.
    #[error("no live version of {crate_name} satisfies its declared requirement")]
    NoVersionAdmitted {
        /// Crate whose declaration admits nothing.
        crate_name: String,
    },
    /// Every version of a crate is yanked.
    #[error("every version of {crate_name} is yanked")]
    NoLiveVersion {
        /// Crate that was looked up.
        crate_name: String,
    },
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::DepsFreshError;

    #[test]
    fn index_errors_keep_the_original_native_cause_at_both_boundaries() {
        for missing in [false, true] {
            let pointer = Box::new(crates_index::Error::Url("invalid registry URL".into()));
            let address = std::ptr::from_ref(pointer.as_ref());
            let failure = if missing {
                DepsFreshError::IndexEntryMissing {
                    crate_name: "sample".into(),
                    source: pointer.into(),
                }
            } else {
                DepsFreshError::IndexOpen(pointer.into())
            };
            let source = failure.source().unwrap();
            assert_eq!(
                std::ptr::from_ref(source.downcast_ref::<crates_index::Error>().unwrap()),
                address
            );
            assert!(!source.is::<Box<crates_index::Error>>());
            assert!(
                matches!(source.downcast_ref::<crates_index::Error>().unwrap(),
                crates_index::Error::Url(message) if message == "invalid registry URL")
            );
        }
    }

    #[test]
    fn malformed_manifest_keeps_the_original_parser_cause() {
        let pointer = Box::new(toml::from_str::<toml::Value>("[").unwrap_err());
        let address = std::ptr::from_ref(pointer.as_ref());
        let failure = DepsFreshError::ManifestMalformed {
            path: "Cargo.toml".into(),
            source: pointer.into(),
        };
        let source = failure.source().unwrap();
        assert_eq!(
            std::ptr::from_ref(source.downcast_ref::<toml::de::Error>().unwrap()),
            address
        );
        assert!(!source.is::<Box<toml::de::Error>>());
    }
}
