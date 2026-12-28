use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

/// Decoded handler call reaching a declared common-runtime import slot.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Builder, Serialize, Deserialize,
)]
pub struct SehHandlerCall {
    /// Original encoded call instruction.
    pub instruction: VirtualAddress,
    /// Declared import slot reached through the original transfer resolution.
    pub import_slot: VirtualAddress,
}
