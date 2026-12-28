use std::cmp::Ordering;
use std::fmt;

use semver::Version;
use serde::{Deserialize, Serialize};

use super::constants::SHIPPED_FORMATS;
use super::error::FormatError;
use crate::constants::{FORMAT_VERSION_MAJOR, FORMAT_VERSION_MINOR, FORMAT_VERSION_PATCH};

/// Canonical format marker with exact shipped-representation forward admission.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct FormatVersion(Version);

impl FormatVersion {
    /// The version this release writes and reads.
    #[must_use]
    pub const fn current() -> Self {
        Self(Version::new(
            FORMAT_VERSION_MAJOR,
            FORMAT_VERSION_MINOR,
            FORMAT_VERSION_PATCH,
        ))
    }

    /// Version with the given numbers.
    #[must_use]
    pub const fn new(major: u64, minor: u64, patch: u64) -> Self {
        Self(Version::new(major, minor, patch))
    }

    /// Accepts the version when this release can read a project written with it.
    ///
    /// # Errors
    ///
    /// Newer or unknown older representations retain distinct typed refusals.
    pub fn check_supported(&self) -> Result<(), FormatError> {
        self.check_against(&Self::current())
    }

    /// Admit this representation for the declared release target.
    ///
    /// # Errors
    /// Newer or unknown older representations retain distinct typed refusals.
    pub fn check_against(&self, supported: &Self) -> Result<(), FormatError> {
        match self.cmp(supported) {
            Ordering::Equal => Ok(()),
            Ordering::Greater => Err(FormatError::Newer {
                found: self.to_string(),
                supported: supported.to_string(),
            }),
            Ordering::Less if SHIPPED_FORMATS.contains(self) => Ok(()),
            Ordering::Less => Err(FormatError::UpgradeUnavailable {
                found: self.to_string(),
                supported: supported.to_string(),
            }),
        }
    }
}

impl fmt::Display for FormatVersion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, formatter)
    }
}

impl TryFrom<String> for FormatVersion {
    type Error = FormatError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        match Version::parse(&text) {
            Ok(version) => Ok(Self(version)),
            Err(source) => Err(FormatError::Malformed { text, source }),
        }
    }
}

impl From<FormatVersion> for String {
    fn from(version: FormatVersion) -> Self {
        version.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::{FormatError, FormatVersion};

    fn bumped(version: &FormatVersion, major: u64) -> FormatVersion {
        FormatVersion::new(version.0.major + major, version.0.minor, version.0.patch)
    }

    #[test]
    fn the_current_version_is_supported() {
        assert!(FormatVersion::current().check_supported().is_ok());
    }

    #[test]
    fn both_shipped_representations_are_admitted_by_the_next_format() {
        let target = FormatVersion::new(0, 0, 3);
        for source in [FormatVersion::new(0, 0, 1), FormatVersion::new(0, 0, 2)] {
            assert!(source.check_against(&target).is_ok(), "{source}");
        }
        for source in ["0.0.0", "0.0.2-unknown", "0.0.2+unknown"] {
            let source = FormatVersion::try_from(source.to_owned()).unwrap();
            assert!(matches!(
                source.check_against(&target),
                Err(FormatError::UpgradeUnavailable { .. })
            ));
        }
        assert!(matches!(
            FormatVersion::new(0, 0, 2).check_against(&FormatVersion::new(0, 0, 1)),
            Err(FormatError::Newer { .. })
        ));
    }

    #[test]
    fn the_third_shipped_representation_has_an_exact_forward_path() {
        let target = FormatVersion::new(0, 0, 4);
        assert!(FormatVersion::new(0, 0, 3).check_against(&target).is_ok());
        for source in ["0.0.3-unknown", "0.0.3+unknown"] {
            let source = FormatVersion::try_from(source.to_owned()).unwrap();
            assert!(matches!(
                source.check_against(&target),
                Err(FormatError::UpgradeUnavailable { .. })
            ));
        }
    }

    #[test]
    fn the_inline_review_format_has_an_exact_forward_path() {
        let target = FormatVersion::new(0, 0, 5);
        let shipped = FormatVersion::new(0, 0, 4);
        assert!(shipped.check_against(&target).is_ok());
        for source in ["0.0.4-unknown", "0.0.4+unknown"] {
            let source = FormatVersion::try_from(source.to_owned()).unwrap();
            assert!(matches!(
                source.check_against(&target),
                Err(FormatError::UpgradeUnavailable { .. })
            ));
        }
        assert!(matches!(
            target.check_against(&shipped),
            Err(FormatError::Newer { .. })
        ));
    }

    #[test]
    fn a_newer_version_is_refused_naming_both_versions() {
        let newer = bumped(&FormatVersion::current(), 1);
        let error = newer.check_supported().unwrap_err();
        assert!(matches!(
            &error,
            FormatError::Newer { found, supported }
                if *found == newer.to_string() && *supported == FormatVersion::current().to_string()
        ));
        assert!(error.to_string().contains(&newer.to_string()));
    }

    #[test]
    fn an_older_version_is_refused_for_lack_of_an_upgrade_step() {
        let supported = FormatVersion::new(2, 0, 0);
        let older = FormatVersion::new(1, 9, 9);
        assert!(matches!(
            older.check_against(&supported),
            Err(FormatError::UpgradeUnavailable { found, supported })
                if found == "1.9.9" && supported == "2.0.0"
        ));
    }

    #[test]
    fn a_version_round_trips_through_its_text() {
        let version = FormatVersion::new(3, 1, 4);
        let json = serde_json::to_string(&version).unwrap();
        assert_eq!(json, "\"3.1.4\"");
        assert_eq!(
            serde_json::from_str::<FormatVersion>(&json).unwrap(),
            version
        );
    }

    #[test]
    fn a_malformed_version_is_refused() {
        assert!(serde_json::from_str::<FormatVersion>("\"three\"").is_err());
    }
}
