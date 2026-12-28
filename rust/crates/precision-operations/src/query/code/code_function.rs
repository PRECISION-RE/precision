use precision_binary_model::VirtualAddress;

use crate::query::{AddressPlacement, FunctionRow};

/// The function a code view shows and the address that selected it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeFunction {
    /// Runtime form of the queried address.
    pub address: VirtualAddress,
    /// Where the queried address stands.
    pub placement: AddressPlacement,
    /// The function shown.
    pub function: FunctionRow,
    /// Entries of every function holding the queried address, in entry order.
    pub holding: Vec<VirtualAddress>,
}
