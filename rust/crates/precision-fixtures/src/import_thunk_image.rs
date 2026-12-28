/// PE32 calls through chained jumps to named and ordinal import slots.
///
/// The IAT contains a mapped code address to expose accidental pointer dereferencing.
#[must_use]
pub fn import_thunk_image() -> Vec<u8> {
    let mut bytes = crate::small_image();
    bytes[0x200..].fill(0);
    let mut put = |offset: usize, content: &[u8]| {
        bytes[offset..offset + content.len()].copy_from_slice(content);
    };
    put(0x100, &0x1100_u32.to_le_bytes());
    put(0x104, &40_u32.to_le_bytes());
    put(0x180, &0x200_u32.to_le_bytes());
    put(
        0x200,
        &[0xe8, 11, 0, 0, 0, 0xff, 0x15, 0x54, 0x11, 0x40, 0, 0xc3],
    );
    put(0x210, &[0xeb, 6]);
    put(0x218, &[0xff, 0x25, 0x50, 0x11, 0x40, 0]);
    put(0x220, &[0xc3]);
    put(0x300, &0x1140_u32.to_le_bytes());
    put(0x30c, &0x1160_u32.to_le_bytes());
    put(0x310, &0x1150_u32.to_le_bytes());
    put(0x340, &0x1180_u32.to_le_bytes());
    put(0x344, &0x8000_0007_u32.to_le_bytes());
    put(0x350, &0x0040_1020_u32.to_le_bytes());
    put(0x354, &0x0040_1020_u32.to_le_bytes());
    put(0x360, b"KERNEL32.dll\0");
    put(0x380, &[0, 0]);
    put(0x382, b"ExitProcess\0");
    bytes
}
