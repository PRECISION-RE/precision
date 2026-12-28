use crate::msvc_rtti_image;

/// PE32 with VC8 unwind, typed catch, ellipsis catch and expected-type metadata.
#[must_use]
pub fn msvc_exceptions_image() -> Vec<u8> {
    let mut bytes = msvc_rtti_image();
    bytes[0x400..0x800].fill(0);
    bytes[0x200..0x400].fill(0xcc);
    for offset in [0x200, 0x220, 0x230, 0x240, 0x250] {
        bytes[offset] = 0xc3;
    }
    bytes[0x260..0x26a].copy_from_slice(&[0xb8, 0, 0x20, 0x40, 0, 0xe9, 0x96, 0xff, 0xff, 0xff]);
    let mut words = |offset: usize, values: &[u32]| {
        for (index, value) in values.iter().enumerate() {
            let start = 0x400 + offset + index * 4;
            bytes[start..start + 4].copy_from_slice(&value.to_le_bytes());
        }
    };
    words(
        0,
        &[
            0xb993_0522,
            3,
            0x0040_2040,
            1,
            0x0040_2060,
            0,
            0,
            0x0040_20c0,
            1,
        ],
    );
    words(0x40, &[u32::MAX, 0x0040_1020, 0, 0, 1, 0x0040_1030]);
    words(0x60, &[0, 1, 2, 2, 0x0040_2080]);
    words(
        0x80,
        &[9, 0x0040_2100, (-12_i32).cast_unsigned(), 0x0040_1040],
    );
    words(0x90, &[0, 0, 0, 0x0040_1050]);
    words(0xc0, &[1, 0x0040_20d0]);
    words(0xd0, &[1, 0x0040_2100, 16, 0]);
    bytes[0x508..0x50b].copy_from_slice(b".H\0");
    bytes
}
