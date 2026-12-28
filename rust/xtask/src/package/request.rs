use std::path::Path;

use precision_build_provenance::BuildTarget;

use super::{FeatureName, ProfileName};

/// Borrowed production transaction inputs; the marker is issued by the packager.
#[derive(Debug, Clone, Copy, bon::Builder)]
pub struct PackageRequest<'a> {
    /// Root holding atomically published bundles and private staging.
    pub output: &'a Path,
    /// Native compiler target; cross-target admission requires a qualified runner.
    pub target: Option<&'a BuildTarget>,
    /// Explicit requested Cargo profile.
    pub profile: &'a ProfileName,
    /// Requested additional application features.
    pub features: &'a [FeatureName],
    /// Cargo default-feature selection.
    pub no_default_features: bool,
}
