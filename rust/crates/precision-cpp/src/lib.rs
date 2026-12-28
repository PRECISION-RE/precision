//! Shared C++ class hierarchy and virtual table evidence.
#![forbid(unsafe_code)]

mod exceptions;
mod names;
mod rtti;
mod virtual_tables;

pub use names::{CppTypeName, CppTypeNameKind, MAX_CPP_TYPE_NAME_BYTES};
pub use rtti::{MemberDisplacement, RttiBase, RttiClass};
pub use virtual_tables::{
    VirtualMethodIndex, VirtualMethodSlot, VirtualTable, VirtualTableBoundary,
};

pub use virtual_tables::{ObjectVirtualPointerWrite, RttiVirtualTable, VirtualPointerWriteOrigin};

pub use exceptions::ExceptionRegistration;
pub use exceptions::{CatchableType, ThrowInfo};
pub use exceptions::{
    ExceptionCatch, ExceptionFunction, ExceptionSpecification, ExceptionState, ExceptionTry,
    ExceptionUnwind, ExceptionVersion,
};
