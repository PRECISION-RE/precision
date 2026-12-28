//! What the compatibility diff compares.

/// Prefix of the packages that make up the contract; the files imported from elsewhere are not compared.
pub(super) const CONTRACT_PACKAGE_PREFIX: &str = "precision.";

/// What a removed element leaves unreserved: only its number.
pub(super) const NUMBER_UNRESERVED: &str = "its number";

/// What a removed element leaves unreserved: only its name.
pub(super) const NAME_UNRESERVED: &str = "its name";

/// What a removed element leaves unreserved: its number and its name.
pub(super) const BOTH_UNRESERVED: &str = "its number and its name";

/// Description of a rule that did not exist in the earlier version.
pub(super) const NO_EARLIER_RULE: &str = "none";
