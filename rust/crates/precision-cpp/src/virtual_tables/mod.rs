mod virtual_method_index;
mod virtual_method_slot;
mod virtual_table;
mod virtual_table_boundary;

pub use virtual_method_index::VirtualMethodIndex;
pub use virtual_method_slot::VirtualMethodSlot;
pub use virtual_table::VirtualTable;
pub use virtual_table_boundary::VirtualTableBoundary;

mod object_virtual_pointer_write;
mod rtti_virtual_table;
mod virtual_pointer_write_origin;

pub use object_virtual_pointer_write::ObjectVirtualPointerWrite;
pub use rtti_virtual_table::RttiVirtualTable;
pub use virtual_pointer_write_origin::VirtualPointerWriteOrigin;
