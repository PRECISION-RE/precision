mod address_reference;
pub(crate) mod byte_classes;
mod coff_byte_class;
mod coff_byte_class_range;

pub(crate) use address_reference::is_address_reference;
pub use coff_byte_class::CoffByteClass;
pub use coff_byte_class_range::CoffByteClassRange;
