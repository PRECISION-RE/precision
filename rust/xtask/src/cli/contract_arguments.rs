use clap::Args;

/// Arguments of the contract compatibility gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Args)]
pub struct ContractCompatibilityArguments {
    /// Fail when no baseline has been written yet, instead of passing without comparing.
    #[arg(long, env = "XTASK_CONTRACT_REQUIRE_BASELINE")]
    pub require_baseline: bool,
}

/// Arguments of the command that writes the baseline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Args)]
pub struct ContractBaselineArguments {
    /// Replace the baseline even when the contract breaks the clients of the released contract.
    #[arg(long, env = "XTASK_CONTRACT_ALLOW_INCOMPATIBLE")]
    pub allow_incompatible: bool,
}
