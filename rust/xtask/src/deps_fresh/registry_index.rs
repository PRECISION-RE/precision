use super::error::DepsFreshError;
use super::registry_version::RegistryVersion;

/// Answers which versions of a crate a registry offers.
pub trait RegistryIndex {
    /// Versions of `crate_name` that are not yanked, pre-releases included.
    ///
    /// # Errors
    ///
    /// [`DepsFreshError`] when the registry cannot answer for the crate.
    fn live_versions(&self, crate_name: &str) -> Result<Vec<RegistryVersion>, DepsFreshError>;
}
