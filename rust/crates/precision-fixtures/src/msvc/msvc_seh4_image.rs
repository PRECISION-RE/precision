/// PE32 frame registration, imported common handler and scope-only code roots.
#[must_use]
pub fn msvc_seh4_image() -> Vec<u8> {
    let mut bytes = crate::import_thunk_image();
    bytes[0x200..0x300].fill(0xcc);
    let mut put = |offset: usize, content: &[u8]| {
        bytes[offset..offset + content.len()].copy_from_slice(content);
    };
    put(0x200, &[0xe8, 0x1b, 0, 0, 0, 0xc3]);
    put(
        0x220,
        &[
            0x55, 0x8b, 0xec, 0x6a, 0xfe, 0x68, 0xa0, 0x11, 0x40, 0, 0x68, 0x60, 0x10, 0x40, 0,
            0x64, 0xa1, 0, 0, 0, 0, 0x50, 0x83, 0xec, 0x20, 0x8d, 0x45, 0xf0, 0x64, 0xa3, 0, 0, 0,
            0, 0xc7, 0x45, 0xfc, 0, 0, 0, 0, 0xeb, 0x65,
        ],
    );
    put(0x260, &[0xff, 0x15, 0x50, 0x11, 0x40, 0, 0xc3]);
    put(0x280, &[0x81, 0x7d, 0xc8, 5, 0, 0, 0xc0, 0xc3]);
    put(0x2a0, &[0xb8, 1, 0, 0, 0, 0xc3]);
    put(
        0x2b0,
        &[0xc7, 0x45, 0xfc, 0xfe, 0xff, 0xff, 0xff, 0xc9, 0xc3],
    );
    put(0x382, b"_except_handler4_common\0");
    for (index, word) in [
        (-2_i32).cast_unsigned(),
        0,
        (-72_i32).cast_unsigned(),
        0,
        (-2_i32).cast_unsigned(),
        0x0040_1080,
        0x0040_10a0,
    ]
    .into_iter()
    .enumerate()
    {
        let offset = 0x3a0 + index * size_of::<u32>();
        bytes[offset..offset + size_of::<u32>()].copy_from_slice(&word.to_le_bytes());
    }
    bytes
}
