use crate::msvc_rtti_image;

/// PE32 with the throw records of one class object and of one `int`, over the types of [`msvc_rtti_image`].
///
/// The record at 0x00402240 throws `Derived` and can be caught as `BaseA` and as the virtual base `BaseV`.
/// The record at 0x00402250 throws `int`.
/// The code pushes both, at 0x00401060 and at 0x00401068.
#[must_use]
pub fn msvc_throw_info_image() -> Vec<u8> {
    let mut bytes = msvc_rtti_image();
    let mut words = |offset: usize, values: &[u32]| {
        for (index, value) in values.iter().enumerate() {
            let start = 0x400 + offset + index * 4;
            bytes[start..start + 4].copy_from_slice(&value.to_le_bytes());
        }
    };
    words(0x240, &[1, 0x0040_1040, 0, 0x0040_2260]);
    words(0x250, &[0, 0, 0, 0x0040_22f0]);
    words(0x260, &[3, 0x0040_2270, 0x0040_228c, 0x0040_22a8]);
    words(0x270, &[0, 0x0040_2080, 0, u32::MAX, 0, 16, 0x0040_1050]);
    words(0x28c, &[0, 0x0040_20a0, 0, u32::MAX, 0, 8, 0]);
    words(0x2a8, &[4, 0x0040_20c0, 4, 8, 4, 4, 0]);
    words(0x2e0, &[0x0040_2200, 0]);
    words(0x2f0, &[1, 0x0040_2300]);
    words(0x300, &[1, 0x0040_22e0, 0, u32::MAX, 0, 4, 0]);
    bytes[0x6e8..0x6eb].copy_from_slice(b".H\0");
    // Each record is pushed, as a `throw` expression compiles before it calls the runtime.
    bytes[0x260..0x266].copy_from_slice(&[0x68, 0x40, 0x22, 0x40, 0x00, 0xc3]);
    bytes[0x268..0x26e].copy_from_slice(&[0x68, 0x50, 0x22, 0x40, 0x00, 0xc3]);
    bytes
}
