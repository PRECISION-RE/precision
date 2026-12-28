use super::ExceptionState;
use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

/// One state transition and its optional unwind action.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Builder, Serialize, Deserialize)]
pub struct ExceptionUnwind {
    /// Address of the encoded unwind-map entry.
    pub descriptor: VirtualAddress,
    /// State associated with this map index.
    pub state: ExceptionState,
    /// State after the action, including the blank state.
    pub to_state: ExceptionState,
    /// Cleanup funclet, absent for a no-action transition.
    pub action: Option<VirtualAddress>,
}
