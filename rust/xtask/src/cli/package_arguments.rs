use std::path::PathBuf;

use clap::Args;
use precision_build_provenance::BuildTarget;

use crate::package::{FeatureName, ProfileName};

/// Workspace production packaging parameters.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct PackageArguments {
    /// Directory receiving complete bundles, each named by its build instance.
    #[arg(long, env = "XTASK_PACKAGE_OUTPUT")]
    pub output: PathBuf,
    /// Compiler target; defaults to the qualified native host.
    #[arg(long, env = "XTASK_PACKAGE_TARGET")]
    pub target: Option<BuildTarget>,
    /// Requested Cargo profile.
    #[arg(long, env = "XTASK_PACKAGE_PROFILE", default_value = crate::package::constants::DEFAULT_PROFILE)]
    pub profile: ProfileName,
    /// Additional application features.
    #[arg(long, env = "XTASK_PACKAGE_FEATURES", value_delimiter = ',')]
    pub features: Vec<FeatureName>,
    /// Disable the application's Cargo default features.
    #[arg(long, env = "XTASK_PACKAGE_NO_DEFAULT_FEATURES")]
    pub no_default_features: bool,
}
