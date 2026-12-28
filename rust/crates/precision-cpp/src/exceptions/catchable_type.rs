use crate::{CppTypeName, MemberDisplacement};
use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

/// MSVC `CatchableType`: one type whose handler can receive a thrown object.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Builder, Serialize, Deserialize)]
pub struct CatchableType {
    /// Address of the record.
    pub descriptor: VirtualAddress,
    /// Unmodified property flags, including simple type, reference only and virtual base.
    pub properties: u32,
    /// Runtime type descriptor identifying the type.
    pub type_descriptor: VirtualAddress,
    /// Original decorated type name, of a class or of any other thrown type.
    pub decorated_name: CppTypeName,
    /// Displacement from the thrown object to this type.
    pub displacement: MemberDisplacement,
    /// Encoded object size or offset.
    pub size_or_offset: i32,
    /// Copy constructor, absent for a type copied byte for byte.
    pub copy_function: Option<VirtualAddress>,
}
