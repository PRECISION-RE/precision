//! Precision workspace dependency and contract gates, with native production packaging.

#![forbid(unsafe_code)]

mod analysis_semantics;
mod application;
mod bindings;
mod cargo;
mod cli;
mod contract_compatibility;
mod deny;
mod deps_fresh;
mod package;
mod purity;
mod workspace;

pub use analysis_semantics::{NativeSemanticsError, NativeSemanticsGate};
pub use application::{ApplicationError, GateOutcome, run};
pub use bindings::{
    BindingKind, BindingsRegister, BindingsRegisterError, BindingsRegisterGate, MemberDependencies,
    RegisterReport, RegisterViolation, RegisteredBinding,
};
pub use cargo::{CargoRunError, CargoRunner};
pub use cli::PackageArguments;
pub use cli::{
    CommandLine, ContractBaselineArguments, ContractCompatibilityArguments, DepsFreshArguments,
    GateCommand,
};
pub use contract_compatibility::{
    BaselineWritten, CompatibilityVerdict, ContractCompatibilityGate, ContractError,
};
pub use deny::{BannedCrate, DenyPolicy, DenyPolicyError};
pub use deps_fresh::{
    Blocker, CheckedPackage, DependentRequirement, DepsFreshError, DepsFreshGate, FindingCause,
    FreshnessFinding, FreshnessReport, HeldBackListing, RegistryIndex, RegistryVersion,
    WaivedFinding, Waiver, WaiverRegister, WaiverRegisterError,
};
pub use package::{CargoName, FeatureName, PackageError, PackageRequest, ProfileName, package};
pub use purity::{
    PurityError, PurityProbe, PurityReport, PurityViolation, ResolvedPackage, TargetGraph,
};
pub use workspace::WorkspaceFiles;
