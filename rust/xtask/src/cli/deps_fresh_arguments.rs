use clap::Args;

/// Arguments of the freshness gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Args)]
pub struct DepsFreshArguments {
    /// Read the registry index cache as it stands instead of refreshing it through cargo first.
    #[arg(long, env = "XTASK_DEPS_FRESH_NO_REFRESH")]
    pub no_refresh: bool,
}
