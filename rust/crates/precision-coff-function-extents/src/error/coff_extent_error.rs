use precision_binary_model::AddressError;
use precision_claims::FunctionBodyError;
use precision_coff::CoffReadError;
use precision_coff_flow::CoffFlowError;

/// Original admission, traversal or body construction refusal of the whole material.
#[derive(Debug, thiserror::Error)]
pub enum CoffExtentError {
    /// The original object could not be read.
    #[error("original COFF object could not be read")]
    Source(#[source] CoffReadError),
    /// The rooted traversal of an original section was refused.
    #[error("original COFF traversal was refused")]
    Flow(#[source] CoffFlowError),
    /// A byte range of the file image could not be represented.
    #[error("function body range is not representable in the file image")]
    Range(#[source] AddressError),
    /// The canonical body could not be formed from its ranges.
    #[error("function body could not be formed")]
    Body(#[source] FunctionBodyError),
    /// The material is a short import, which has no object sections to qualify.
    #[error("short import material has no object sections")]
    ImportMaterial,
    /// The object is not a 32-bit x86 object, the only machine the decoder contract admits.
    #[error("machine {machine:?} is not 32-bit x86")]
    Machine {
        /// Actual source header discriminator.
        machine: object::pe::Machine,
    },
}

impl From<CoffReadError> for CoffExtentError {
    /// Every original read failure, including the budget stop, is the source refusal.
    fn from(error: CoffReadError) -> Self {
        Self::Source(error)
    }
}

impl From<CoffFlowError> for CoffExtentError {
    /// Every traversal refusal, including its budget stop, is the flow refusal.
    fn from(error: CoffFlowError) -> Self {
        Self::Flow(error)
    }
}

impl From<AddressError> for CoffExtentError {
    /// An unrepresentable file-image range is the range refusal.
    fn from(error: AddressError) -> Self {
        Self::Range(error)
    }
}

impl From<FunctionBodyError> for CoffExtentError {
    /// A malformed canonical body is the body refusal.
    fn from(error: FunctionBodyError) -> Self {
        Self::Body(error)
    }
}
