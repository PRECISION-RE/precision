use super::{ExceptionSpecification, ExceptionTry, ExceptionUnwind, ExceptionVersion};
use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

/// MSVC exception metadata without an inferred parent function boundary.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Builder, Serialize, Deserialize)]
pub struct ExceptionFunction {
    /// Address of the compiler's `FuncInfo` descriptor.
    pub descriptor: VirtualAddress,
    /// Encoded registration candidates, ordered by assignment address.
    #[builder(default)]
    pub registrations: Vec<super::ExceptionRegistration>,
    /// Compiler generation selecting the encoded layout.
    pub version: ExceptionVersion,
    /// High-order BBT processing flags from the magic word.
    pub bbt_flags: u32,
    /// Encoded number of exception states.
    pub state_count: u32,
    /// Encoded unwind-map address, absent for a null pointer.
    pub unwind_map: Option<VirtualAddress>,
    /// Ordered unwind transitions, including null actions.
    pub unwind: Vec<ExceptionUnwind>,
    /// Encoded try-map address, absent for a null pointer.
    pub try_map: Option<VirtualAddress>,
    /// Ordered try/catch regions.
    pub tries: Vec<ExceptionTry>,
    /// Reserved PE32 IP-map entry count, preserved without reinterpretation.
    pub ip_map_count: u32,
    /// Reserved PE32 IP-map pointer, preserved without reinterpretation.
    pub ip_map: Option<VirtualAddress>,
    /// Expected-type list available from the VC7 generation.
    pub specification: Option<ExceptionSpecification>,
    /// Exception-model flags available from the VC8 generation.
    pub flags: Option<i32>,
}
