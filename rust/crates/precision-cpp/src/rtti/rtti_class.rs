use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

use super::RttiBase;
use crate::CppTypeName;

/// RTTI hierarchy evidence; object size and non-base members are not encoded here.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Builder, Serialize, Deserialize)]
pub struct RttiClass {
    /// Runtime type descriptor identifying the complete class.
    pub type_descriptor: VirtualAddress,
    /// Original decorated type name.
    pub decorated_name: CppTypeName,
    /// Class hierarchy descriptor address.
    pub hierarchy: VirtualAddress,
    /// Unmodified hierarchy flags.
    pub attributes: u32,
    /// Flattened preorder hierarchy; the first entry describes the complete class.
    pub bases: Vec<RttiBase>,
}
