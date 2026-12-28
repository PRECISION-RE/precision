use thiserror::Error;

use crate::bindings::BindingsRegisterError;
use crate::contract_compatibility::ContractError;
use crate::deps_fresh::DepsFreshError;
use crate::purity::PurityError;

/// Failure running a gate, as opposed to a gate that ran and failed.
#[derive(Debug, Error)]
pub enum ApplicationError {
    /// The native semantics gate could not run.
    #[error("the native semantics gate could not run")]
    NativeSemantics(#[from] crate::NativeSemanticsError),
    /// The production package transaction failed.
    #[error("the production package transaction failed")]
    Package(#[from] crate::package::PackageError),
    /// The freshness gate could not run.
    #[error("the freshness gate could not run")]
    DepsFresh(#[from] DepsFreshError),
    /// The purity probe could not run.
    #[error("the purity probe could not run")]
    Purity(#[from] PurityError),
    /// The bindings register check could not run.
    #[error("the bindings register check could not run")]
    BindingsRegister(#[from] BindingsRegisterError),
    /// The contract gate could not run.
    #[error("the contract gate could not run")]
    Contract(#[from] ContractError),
}
