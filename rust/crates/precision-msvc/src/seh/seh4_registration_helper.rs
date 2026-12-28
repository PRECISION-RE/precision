use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

/// Complete helper setup supporting a caller-owned SEH4 registration hypothesis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Builder, Serialize, Deserialize)]
pub struct Seh4RegistrationHelper {
    /// Encoded direct-call destination containing the complete helper.
    pub entry: VirtualAddress,
    /// Actual helper instruction storing the frame-record address into FS:0.
    pub registration_instruction: VirtualAddress,
    /// Caller-supplied stack allocation, retained without runtime allocation.
    pub stack_allocation_bytes: u32,
    /// Absolute security-cookie operand; its contents remain unread.
    pub security_cookie: VirtualAddress,
    /// Helper also stores the GS cookie in the frame.
    pub stores_gs_cookie: bool,
}
