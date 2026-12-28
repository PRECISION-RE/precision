use precision_coff::CoffReadError;
use precision_pass_host::PassStop;

/// Original input admission or cumulative traversal refusal.
#[derive(Debug, thiserror::Error)]
pub enum CoffFlowError {
    /// Original source reader refusal.
    #[error("original COFF source could not be read")]
    Source(#[source] CoffReadError),
    /// Original pass resource or deadline refusal.
    #[error("original COFF traversal budget refused work")]
    Budget(#[from] PassStop),
    /// Source machine does not match the x86 decoder contract.
    #[error("source machine {machine:?} is not 32-bit x86")]
    Machine {
        /// Actual source header discriminator.
        machine: object::pe::Machine,
    },
    /// The source names no object section at the requested index; short imports have none.
    #[error("source material has no object section")]
    NoSection,
    /// The source has no symbol table, so its section labels are unknown.
    #[error("source material has no symbol table")]
    NoSymbolTable,
    /// Section flags do not permit instruction traversal.
    #[error("section {section:?} is not executable")]
    NonExecutable {
        /// Original section identity.
        section: object::SectionIndex,
    },
    /// Original bytes are absent.
    #[error("section {section:?} has no original backing")]
    UnbackedSection {
        /// Original section identity.
        section: object::SectionIndex,
    },
}

impl From<CoffReadError> for CoffFlowError {
    /// A stopped source read is the budget refusal, every other read failure stays source.
    fn from(error: CoffReadError) -> Self {
        match error {
            CoffReadError::Stopped(stop) => Self::Budget(stop),
            other => Self::Source(other),
        }
    }
}
