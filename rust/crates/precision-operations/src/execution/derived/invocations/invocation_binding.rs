use precision_binary_model::InputIdentity;
use serde::{Deserialize, Serialize};

/// Actual session and committed observation mutation counter of one invocation view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, bon::Builder)]
pub struct InvocationBinding {
    /// Fresh identity of this Operations instance.
    pub session: InputIdentity,
    /// Revision advanced by every committed observation replacement.
    pub revision: u64,
}
