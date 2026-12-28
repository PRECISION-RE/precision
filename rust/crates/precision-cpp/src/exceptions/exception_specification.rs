use super::ExceptionCatch;
use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

/// Compiler-declared expected exception types, distinct from active catches.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Builder, Serialize, Deserialize)]
pub struct ExceptionSpecification {
    /// Address of the `ESTypeList` header.
    pub descriptor: VirtualAddress,
    /// Encoded type-array address.
    pub type_array: VirtualAddress,
    /// `HandlerType` entries describing expected types.
    pub types: Vec<ExceptionCatch>,
}
