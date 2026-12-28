use std::io;
use std::path::PathBuf;

use precision_contract_projection::{
    CompatibilityReport, CompileError, DescriptorError, GuardrailReport,
};
use thiserror::Error;

/// Failure running a contract gate, as opposed to a gate that ran and found an incompatibility.
#[derive(Debug, Error)]
pub enum ContractError {
    /// The contract sources do not compile.
    #[error("the contract sources do not compile")]
    Compile(#[from] CompileError),
    /// A descriptor set cannot be read by the descriptor model.
    #[error("a descriptor set cannot be read")]
    Descriptor(#[from] DescriptorError),
    /// The contract breaks a guardrail, so no baseline is written from it.
    #[error("the contract breaks its guardrails:\n{0}")]
    Guardrails(GuardrailReport),
    /// The baseline exists but could not be read.
    #[error("could not read the baseline {}", path.display())]
    ReadBaseline {
        /// File that was read.
        path: PathBuf,
        /// Operating-system error.
        #[source]
        source: io::Error,
    },
    /// The baseline could not be written.
    #[error("could not write the baseline {}", path.display())]
    WriteBaseline {
        /// File or directory that was written.
        path: PathBuf,
        /// Operating-system error.
        #[source]
        source: io::Error,
    },
    /// The contract is incompatible with the baseline it would replace.
    #[error("the contract is incompatible with the baseline it would replace:\n{0}")]
    IncompatibleWithBaseline(CompatibilityReport),
}
