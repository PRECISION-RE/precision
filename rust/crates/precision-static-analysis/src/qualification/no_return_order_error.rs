use precision_binary_model::VirtualAddress;
use thiserror::Error;

/// The borrowed address sequence is not strictly increasing.
#[derive(Debug, Error)]
#[error("return-fact address {address:?} does not follow {previous:?} in strict order")]
pub struct NoReturnOrderError {
    /// The preceding element in the supplied sequence.
    pub previous: VirtualAddress,
    /// The first element out of order or repeated.
    pub address: VirtualAddress,
}
