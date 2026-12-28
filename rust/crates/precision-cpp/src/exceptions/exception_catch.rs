use crate::CppTypeName;
use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

/// Catch handler or expected-type descriptor in MSVC exception metadata.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Builder, Serialize, Deserialize)]
pub struct ExceptionCatch {
    /// Address of the encoded `HandlerType` entry.
    pub descriptor: VirtualAddress,
    /// Uninterpreted handler adjectives.
    pub adjectives: u32,
    /// Type descriptor, absent for an ellipsis catch.
    pub type_descriptor: Option<VirtualAddress>,
    /// Bounded decorated type name, absent for an ellipsis catch.
    pub decorated_name: Option<CppTypeName>,
    /// Encoded displacement of the catch object in the establisher frame.
    pub object_displacement: i32,
    /// Handler funclet, absent for an expected-type list entry.
    pub handler: Option<VirtualAddress>,
}
