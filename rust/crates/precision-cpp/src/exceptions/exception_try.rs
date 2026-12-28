use super::{ExceptionCatch, ExceptionState};
use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

/// Encoded try-state interval and its ordered catch descriptors.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Builder, Serialize, Deserialize)]
pub struct ExceptionTry {
    /// Address of the `TryBlockMapEntry`.
    pub descriptor: VirtualAddress,
    /// Inclusive first protected state.
    pub low: ExceptionState,
    /// Inclusive last protected state.
    pub high: ExceptionState,
    /// Highest state belonging to this region's catch handlers.
    pub catch_high: ExceptionState,
    /// Encoded handler-array address.
    pub handler_array: VirtualAddress,
    /// Catch handlers in encoded order.
    pub catches: Vec<ExceptionCatch>,
}
