use super::TransferDestination;
use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

/// Static transfer hypothesis; no pointer contents or runtime state are inferred.
#[derive(Debug, Clone, PartialEq, Eq, Builder, Serialize, Deserialize)]
pub struct TransferResolution {
    /// Unconditional jump instructions in traversal order, each included once.
    pub path: Vec<VirtualAddress>,
    /// Terminal evidence reached by the chain.
    pub destination: TransferDestination,
}
