use precision_binary_model::VirtualAddress;

use crate::query::FunctionName;

/// A name effective facts give an address a line covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeName {
    /// Runtime address the name is set at: the line's own, or one the line covers.
    pub address: VirtualAddress,
    /// The name.
    pub name: FunctionName,
}
