use clap::Subcommand;

use super::contract_arguments::{ContractBaselineArguments, ContractCompatibilityArguments};
use super::deps_fresh_arguments::DepsFreshArguments;
use super::package_arguments::PackageArguments;

/// Gate the task runner executes.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum GateCommand {
    /// Check the complete native-fixture output against its committed semantics pairing.
    AnalysisSemantics,
    /// Re-derive the native-output baseline after assigning a forward semantics version.
    AnalysisSemanticsBaseline,
    /// Build, verify and atomically publish a complete production bundle.
    Package(PackageArguments),
    /// Fail when a direct dependency is below the newest version its registry offers.
    DepsFresh(DepsFreshArguments),
    /// Fail on banned compiled crates or bindings declared outside the bindings register.
    Purity,
    /// Fail when a workspace member depends directly on a registered binding crate without being listed for it.
    BindingsRegister,
    /// Fail when the contract sources are incompatible with the baseline of the last released contract.
    ContractCompatibility(ContractCompatibilityArguments),
    /// Write the descriptor set of the contract sources as the baseline of the released contract.
    ContractBaseline(ContractBaselineArguments),
    /// List every text of an answer declared the product's that no pattern or closed list of the contract fixes.
    ProductTexts,
}
