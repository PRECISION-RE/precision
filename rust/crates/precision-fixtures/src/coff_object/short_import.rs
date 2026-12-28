//! The short import of one symbol from one library: the object-less member that a static library holds for a DLL name.

use std::mem::{offset_of, size_of};

use object::pe::{
    IMAGE_FILE_MACHINE_I386, IMPORT_OBJECT_CODE, IMPORT_OBJECT_HDR_SIG2,
    IMPORT_OBJECT_NAME_NO_PREFIX, IMPORT_OBJECT_NAME_SHIFT, ImportObjectHeader,
};

/// Byte length of the symbol and library names that follow the header.
const NAME_PAIR_BYTES: u32 = 14;
/// The type field: a code import whose name carries no prefix.
const IMPORT_TYPE: u16 =
    (IMPORT_OBJECT_NAME_NO_PREFIX.0 << IMPORT_OBJECT_NAME_SHIFT) | IMPORT_OBJECT_CODE.0;

/// A short import of the symbol `_sample` from the library `x.dll`, with no object symbols and no object sections.
#[must_use]
pub fn short_import_object() -> Vec<u8> {
    let mut bytes = vec![0; size_of::<ImportObjectHeader>()];
    bytes[offset_of!(ImportObjectHeader, sig2)..offset_of!(ImportObjectHeader, version)]
        .copy_from_slice(&IMPORT_OBJECT_HDR_SIG2.to_le_bytes());
    bytes[offset_of!(ImportObjectHeader, machine)..offset_of!(ImportObjectHeader, time_date_stamp)]
        .copy_from_slice(&IMAGE_FILE_MACHINE_I386.0.to_le_bytes());
    bytes[offset_of!(ImportObjectHeader, size_of_data)
        ..offset_of!(ImportObjectHeader, ordinal_or_hint)]
        .copy_from_slice(&NAME_PAIR_BYTES.to_le_bytes());
    bytes[offset_of!(ImportObjectHeader, name_type)..size_of::<ImportObjectHeader>()]
        .copy_from_slice(&IMPORT_TYPE.to_le_bytes());
    bytes.extend_from_slice(b"_sample\0x.dll\0");
    bytes
}
