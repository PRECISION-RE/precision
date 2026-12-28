use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

use super::MemberDisplacement;
use crate::CppTypeName;

/// One entry in the flattened MSVC class hierarchy, including the complete class itself.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Builder, Serialize, Deserialize)]
pub struct RttiBase {
    /// Base class descriptor address.
    pub descriptor: VirtualAddress,
    /// Runtime type descriptor identifying this class.
    pub type_descriptor: VirtualAddress,
    /// Original decorated type name.
    pub decorated_name: CppTypeName,
    /// Nested hierarchy entries following this entry.
    pub contained_bases: u32,
    /// Encoded static and virtual base displacement.
    pub displacement: MemberDisplacement,
    /// Unmodified ABI attributes, including visibility and ambiguity.
    pub attributes: u32,
    /// Optional extended descriptor's class hierarchy.
    pub class_hierarchy: Option<VirtualAddress>,
}
