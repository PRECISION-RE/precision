use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

/// One indexed compiler scope record without inferred function boundaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Builder, Serialize, Deserialize)]
pub struct SehScopeRecord {
    /// Encoded position in the scope record array.
    pub index: u32,
    /// Exact encoded parent level, including the layout's terminal sentinel.
    pub enclosing_level: i32,
    /// Filter pointer, absent for a finally record.
    pub filter: Option<VirtualAddress>,
    /// Exception-handler or finally pointer, absent for a null field.
    pub handler: Option<VirtualAddress>,
}
