use std::mem::size_of;

use object::pe::{
    IMAGE_SCN_CNT_CODE, IMAGE_SCN_CNT_INITIALIZED_DATA, IMAGE_SCN_MEM_DISCARDABLE,
    IMAGE_SCN_MEM_EXECUTE, IMAGE_SCN_MEM_READ, IMAGE_SYM_DTYPE_FUNCTION, IMAGE_SYM_DTYPE_SHIFT,
    ImageRelocation,
};

/// Bytes of one relocation table record, the size of the object crate record.
pub(super) const RELOCATION_BYTES: usize = size_of::<ImageRelocation>();
/// Bytes of the string table length field that starts the string table.
pub(super) const STRING_TABLE_LENGTH_BYTES: usize = 4;
/// Zero bytes that close a function auxiliary record after its size field.
pub(super) const FUNCTION_AUXILIARY_TAIL_BYTES: usize = 10;
/// Raw symbol type of a function: the function derived type in the high byte.
pub(super) const FUNCTION_TYPE: u16 = IMAGE_SYM_DTYPE_FUNCTION.0 << IMAGE_SYM_DTYPE_SHIFT;
/// Raw characteristics of an executable, readable code section.
pub const TEXT_CHARACTERISTICS: u32 =
    IMAGE_SCN_CNT_CODE.0 | IMAGE_SCN_MEM_EXECUTE.0 | IMAGE_SCN_MEM_READ.0;
/// Raw characteristics of an initialized data section that is readable.
pub const DATA_CHARACTERISTICS: u32 = IMAGE_SCN_CNT_INITIALIZED_DATA.0 | IMAGE_SCN_MEM_READ.0;
/// Raw characteristics of a discardable debug section: initialized data that is readable.
pub const DEBUG_CHARACTERISTICS: u32 =
    IMAGE_SCN_CNT_INITIALIZED_DATA.0 | IMAGE_SCN_MEM_READ.0 | IMAGE_SCN_MEM_DISCARDABLE.0;
