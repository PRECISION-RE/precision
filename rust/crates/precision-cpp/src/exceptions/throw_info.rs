use super::CatchableType;
use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

/// MSVC `_ThrowInfo`: what a `throw` expression hands to the C++ runtime.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Builder, Serialize, Deserialize)]
pub struct ThrowInfo {
    /// Address of the record.
    pub descriptor: VirtualAddress,
    /// Unmodified qualifier flags of the thrown object.
    pub attributes: u32,
    /// Destructor of the thrown object, absent for a type that needs none.
    pub destructor: Option<VirtualAddress>,
    /// Forward compatibility handler, absent for a null pointer.
    pub forward_compat: Option<VirtualAddress>,
    /// Address of the `CatchableTypeArray`.
    pub catchable_type_array: VirtualAddress,
    /// Entry count that the array declares.
    ///
    /// Exceeds the length of `catchable_types` when an entry is refused.
    pub declared_catchable_types: u32,
    /// Readable entries in array order: the thrown type first, then the types that can also catch it.
    pub catchable_types: Vec<CatchableType>,
}
