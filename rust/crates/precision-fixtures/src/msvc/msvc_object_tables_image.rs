use crate::msvc_rtti_image;

/// PE32 object stores and adjacent method tables without RTTI or direct method callers.
#[must_use]
pub fn msvc_object_tables_image() -> Vec<u8> {
    let mut bytes = msvc_rtti_image();
    bytes[0x400..0x800].fill(0);
    bytes[0x240] = 0xc3;
    bytes[0x250..0x257].copy_from_slice(&[0xc7, 0x01, 0, 0x22, 0x40, 0, 0xc3]);
    bytes[0x260..0x268].copy_from_slice(&[0xc7, 0x46, 8, 0x0c, 0x22, 0x40, 0, 0xc3]);
    for (index, value) in [0x0040_1020_u32, 0x0040_1030, 0x0040_1020, 0x0040_1040, 0]
        .into_iter()
        .enumerate()
    {
        let offset = 0x600 + index * 4;
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    bytes
}
