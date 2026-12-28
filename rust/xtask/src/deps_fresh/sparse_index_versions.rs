use crates_index::{HashKind, SparseIndex};
use semver::Version;

use super::constants::CRATES_IO_SPARSE_INDEX_URL;
use super::error::DepsFreshError;
use super::registry_index::RegistryIndex;
use super::registry_version::RegistryVersion;

/// Versions read from the cached crates.io sparse index cargo maintains.
///
/// The cache is read as left by the last cargo command that resolved the crate;
/// the gate refreshes it through cargo first.
#[derive(Debug)]
pub(super) struct SparseIndexVersions {
    index: SparseIndex,
}

impl SparseIndexVersions {
    /// Reader of the crates.io sparse index cache cargo keeps under its home directory.
    ///
    /// The directory is named with the stable hash of the index URL, which current cargo uses.
    ///
    /// # Errors
    ///
    /// [`DepsFreshError::IndexOpen`] when the cache location cannot be determined.
    pub(super) fn open() -> Result<Self, DepsFreshError> {
        SparseIndex::from_url_with_hash_kind(CRATES_IO_SPARSE_INDEX_URL, &HashKind::Stable)
            .map(|index| Self { index })
            .map_err(|source| DepsFreshError::IndexOpen(Box::new(source).into()))
    }
}

impl RegistryIndex for SparseIndexVersions {
    fn live_versions(&self, crate_name: &str) -> Result<Vec<RegistryVersion>, DepsFreshError> {
        let entry = self.index.crate_from_cache(crate_name).map_err(|source| {
            DepsFreshError::IndexEntryMissing {
                crate_name: crate_name.to_owned(),
                source: Box::new(source).into(),
            }
        })?;
        live_versions_of(
            crate_name,
            entry.versions().iter().map(|version| {
                (
                    version.version(),
                    version.is_yanked(),
                    version.rust_version(),
                )
            }),
        )
    }
}

/// Compiler version declared as `1.85` or `1.85.0`; `None` for anything else.
fn parse_rust_version(text: &str) -> Option<Version> {
    let mut parts: Vec<&str> = text.split('.').collect();
    if parts.len() == 2 {
        parts.push("0");
    }
    Version::parse(&parts.join(".")).ok()
}

/// The `(version, yanked, rust version)` entries of `crate_name` without the yanked ones.
fn live_versions_of<'a>(
    crate_name: &str,
    entries: impl IntoIterator<Item = (&'a str, bool, Option<&'a str>)>,
) -> Result<Vec<RegistryVersion>, DepsFreshError> {
    let mut live = Vec::new();
    for (text, yanked, rust_version) in entries {
        let version =
            Version::parse(text).map_err(|source| DepsFreshError::InvalidIndexVersion {
                crate_name: crate_name.to_owned(),
                version: text.to_owned(),
                source,
            })?;
        if !yanked {
            live.push(RegistryVersion {
                version,
                rust_version: rust_version.and_then(parse_rust_version),
            });
        }
    }
    Ok(live)
}

#[cfg(test)]
mod tests {
    use semver::Version;

    use super::{DepsFreshError, RegistryVersion, live_versions_of, parse_rust_version};

    fn live(
        entries: &[(&str, bool, Option<&str>)],
    ) -> Result<Vec<RegistryVersion>, DepsFreshError> {
        live_versions_of("example", entries.iter().copied())
    }

    #[test]
    fn a_yanked_version_is_not_offered() {
        let versions = live(&[("1.0.0", false, None), ("1.1.0", true, None)]).unwrap();
        let offered: Vec<_> = versions
            .iter()
            .map(|entry| entry.version.to_string())
            .collect();
        assert_eq!(offered, ["1.0.0"]);
    }

    #[test]
    fn a_crate_whose_every_version_is_yanked_offers_none() {
        assert_eq!(live(&[("1.0.0", true, None)]).unwrap(), []);
    }

    #[test]
    fn the_declared_compiler_version_is_kept() {
        let versions = live(&[("1.0.0", false, Some("1.85"))]).unwrap();
        assert_eq!(versions[0].rust_version, Some(Version::new(1, 85, 0)));
    }

    #[test]
    fn a_version_that_is_not_semantic_is_reported_with_its_text() {
        let error = live(&[("1.x", false, None)]).unwrap_err();
        assert!(matches!(
            &error,
            DepsFreshError::InvalidIndexVersion { version, .. } if version == "1.x"
        ));
    }

    #[test]
    fn compiler_versions_are_read_with_two_or_three_components() {
        assert_eq!(parse_rust_version("1.85"), Some(Version::new(1, 85, 0)));
        assert_eq!(parse_rust_version("1.85.2"), Some(Version::new(1, 85, 2)));
        assert_eq!(parse_rust_version("nightly"), None);
    }
}
