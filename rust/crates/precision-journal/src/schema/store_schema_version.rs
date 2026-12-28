use std::cmp::Ordering;
use std::fmt;

use semver::Version;

use super::constants::FIRST_SHIPPED_SCHEMA;

use crate::constants::{
    BEFORE_MERGE_EVIDENCE_SCHEMA_PATCH, CONTROL_PREDECESSOR_SCHEMA_PATCH,
    FAMILY_LAYOUT_SCHEMA_PATCH, PREVIOUS_REPRESENTATION_SCHEMA_PATCH,
    SINGLE_VALUE_DERIVED_SCHEMA_PATCH, STORE_SCHEMA_MAJOR, STORE_SCHEMA_MINOR, STORE_SCHEMA_PATCH,
};

/// Store layout marker with exact shipped-representation forward admission.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StoreSchemaVersion(Version);

impl StoreSchemaVersion {
    /// The version this release writes and reads.
    #[must_use]
    pub const fn current() -> Self {
        Self(Version::new(
            STORE_SCHEMA_MAJOR,
            STORE_SCHEMA_MINOR,
            STORE_SCHEMA_PATCH,
        ))
    }

    /// Version with the given numbers.
    #[must_use]
    pub const fn new(major: u64, minor: u64, patch: u64) -> Self {
        Self(Version::new(major, minor, patch))
    }

    /// Reads a version written by [`fmt::Display`].
    ///
    /// # Errors
    ///
    /// The error of the version parser when `text` is not a version number.
    pub fn parse(text: &str) -> Result<Self, semver::Error> {
        Version::parse(text).map(Self)
    }

    /// How this version compares to the one this release reads.
    #[must_use]
    pub fn against_current(&self) -> Ordering {
        self.cmp(&Self::current())
    }

    /// The version of stores that carry a layout control before the family layout is stamped.
    #[must_use]
    pub const fn control_predecessor() -> Self {
        Self(Version::new(
            STORE_SCHEMA_MAJOR,
            STORE_SCHEMA_MINOR,
            CONTROL_PREDECESSOR_SCHEMA_PATCH,
        ))
    }

    /// The version the family layout is stamped with.
    #[must_use]
    pub const fn family_layout() -> Self {
        Self(Version::new(
            STORE_SCHEMA_MAJOR,
            STORE_SCHEMA_MINOR,
            FAMILY_LAYOUT_SCHEMA_PATCH,
        ))
    }

    /// Whether this is the qualified first shipped table representation.
    #[must_use]
    pub fn is_first_shipped(&self) -> bool {
        self == &FIRST_SHIPPED_SCHEMA
    }

    /// The version whose derived rows hold resource bounds as JSON numbers.
    #[must_use]
    pub const fn previous_representation() -> Self {
        Self(Version::new(
            STORE_SCHEMA_MAJOR,
            STORE_SCHEMA_MINOR,
            PREVIOUS_REPRESENTATION_SCHEMA_PATCH,
        ))
    }

    /// Whether this version is [`Self::previous_representation`].
    #[must_use]
    pub fn is_previous_representation(&self) -> bool {
        self == &Self::previous_representation()
    }

    /// The version whose derived catalogue is one value of the whole catalogue.
    #[must_use]
    pub const fn single_value_derived() -> Self {
        Self(Version::new(
            STORE_SCHEMA_MAJOR,
            STORE_SCHEMA_MINOR,
            SINGLE_VALUE_DERIVED_SCHEMA_PATCH,
        ))
    }

    /// Whether this version is [`Self::single_value_derived`].
    #[must_use]
    pub fn is_single_value_derived(&self) -> bool {
        self == &Self::single_value_derived()
    }

    /// Shipped schema whose journal entity images contain only claims.
    #[must_use]
    pub const fn before_merge_evidence() -> Self {
        Self(Version::new(
            STORE_SCHEMA_MAJOR,
            STORE_SCHEMA_MINOR,
            BEFORE_MERGE_EVIDENCE_SCHEMA_PATCH,
        ))
    }

    /// Whether this version is [`Self::before_merge_evidence`].
    #[must_use]
    pub fn is_before_merge_evidence(&self) -> bool {
        self == &Self::before_merge_evidence()
    }

    /// Whether this build shipped, or reads as a predecessor, a store of this version.
    ///
    /// A store of an older version that is none of these is not this build's to classify: no layout check names a
    /// lift for it, as none names one for a store of a newer version.
    #[must_use]
    pub fn is_known_predecessor(&self) -> bool {
        self == &Self::control_predecessor() || self.is_upgradable_predecessor()
    }

    /// Whether the derived rows of a store of this version are discarded and rebuilt by the upgrade of this build.
    ///
    /// The one owner of the set of older schemas an upgrade admits; the admission and [`Self::is_known_predecessor`]
    /// both read it.
    #[must_use]
    pub fn is_upgradable_predecessor(&self) -> bool {
        self.is_first_shipped()
            || self.is_previous_representation()
            || self.is_single_value_derived()
            || self.is_before_merge_evidence()
    }
}

impl fmt::Display for StoreSchemaVersion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, formatter)
    }
}

#[cfg(test)]
mod tests {
    use std::cmp::Ordering;

    use super::StoreSchemaVersion;

    #[test]
    fn the_current_version_compares_equal_to_itself() {
        assert_eq!(
            StoreSchemaVersion::current().against_current(),
            Ordering::Equal
        );
    }

    #[test]
    fn a_version_round_trips_through_its_text() {
        let version = StoreSchemaVersion::new(2, 3, 4);
        assert_eq!(
            StoreSchemaVersion::parse(&version.to_string()).unwrap(),
            version
        );
        assert!(StoreSchemaVersion::parse("two").is_err());
    }

    #[test]
    fn a_higher_major_number_is_newer() {
        let current = StoreSchemaVersion::current();
        let newer = StoreSchemaVersion::new(current.0.major + 1, 0, 0);
        assert_eq!(newer.against_current(), Ordering::Greater);
    }

    #[test]
    fn the_claims_only_predecessor_has_its_own_exact_identity() {
        assert_eq!(
            StoreSchemaVersion::before_merge_evidence(),
            StoreSchemaVersion::new(0, 0, 3)
        );
        assert!(StoreSchemaVersion::new(0, 0, 3).is_before_merge_evidence());
        for patch in [0, 1, 2, 4] {
            assert!(!StoreSchemaVersion::new(0, 0, patch).is_before_merge_evidence());
        }
        assert_eq!(
            StoreSchemaVersion::previous_representation(),
            StoreSchemaVersion::new(0, 0, 2)
        );
        assert!(StoreSchemaVersion::new(0, 0, 1).is_first_shipped());
    }

    #[test]
    fn the_known_predecessors_are_the_control_predecessor_and_the_upgradable_ones() {
        let upgradable: Vec<_> = (0..8)
            .map(|patch| StoreSchemaVersion::new(0, 0, patch))
            .filter(StoreSchemaVersion::is_upgradable_predecessor)
            .collect();
        let known: Vec<_> = (0..8)
            .map(|patch| StoreSchemaVersion::new(0, 0, patch))
            .filter(StoreSchemaVersion::is_known_predecessor)
            .collect();

        let mut expected = upgradable;
        if !expected.contains(&StoreSchemaVersion::control_predecessor()) {
            expected.push(StoreSchemaVersion::control_predecessor());
        }
        expected.sort();
        assert_eq!(known, expected);
        assert!(!known.contains(&StoreSchemaVersion::new(0, 0, 0)));
    }
}
