use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

/// Encoded EAX metadata assignment followed by a direct frame-handler jump.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Builder, Serialize, Deserialize)]
pub struct ExceptionRegistration {
    /// Candidate assignment address, without an inferred function entry.
    pub instruction: VirtualAddress,
    /// Encoded jump destination, without an inferred handler implementation.
    pub handler: VirtualAddress,
}
