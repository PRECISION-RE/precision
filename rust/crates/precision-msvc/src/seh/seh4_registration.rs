use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

/// Typed SEH4-shaped frame registration; handler and table identity remain hypotheses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Builder, Serialize, Deserialize)]
pub struct Seh4Registration {
    /// Frame entry supplying the complete setup pattern.
    pub entry: VirtualAddress,
    /// Unencoded scope-table value pushed by the frame.
    pub descriptor: VirtualAddress,
    /// Handler value pushed after the scope table.
    pub handler: VirtualAddress,
    /// Inline FS:0 store or direct call establishing the helper-generated frame.
    pub instruction: VirtualAddress,
    /// `TryLevel` displacement relative to EBP, derived from the record address.
    pub try_level_displacement: i32,
    /// Complete helper provenance; absent for an inline registration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub helper: Option<super::Seh4RegistrationHelper>,
}
