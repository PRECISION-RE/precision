use semver::Version;

/// Version of a crate that a registry offers and has not yanked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryVersion {
    /// Version of the crate.
    pub version: Version,
    /// Compiler version the crate declares it needs, when it declares one.
    pub rust_version: Option<Version>,
}
