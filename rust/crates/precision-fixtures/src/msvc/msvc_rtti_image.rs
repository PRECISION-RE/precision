use crate::small_image;

/// PE32 with two RTTI-backed virtual tables and multiple/virtual base metadata.
///
/// The entry returns directly; methods at 0x00401020 and 0x00401030 have no direct callers.
#[must_use]
pub fn msvc_rtti_image() -> Vec<u8> {
    let mut bytes = small_image();
    bytes.resize(0x800, 0);
    bytes[0x200..0x400].fill(0xcc);
    for offset in [0x200, 0x220, 0x230] {
        bytes[offset] = 0xc3;
    }
    bytes[0x86..0x88].copy_from_slice(&2_u16.to_le_bytes());
    bytes[0xd0..0xd4].copy_from_slice(&0x3000_u32.to_le_bytes());
    bytes[0x180..0x184].copy_from_slice(&0x200_u32.to_le_bytes());
    bytes[0x1a0..0x1a8].copy_from_slice(b".rdata\0\0");
    for (offset, value) in [
        (0x1a8, 0x400_u32),
        (0x1ac, 0x2000),
        (0x1b0, 0x400),
        (0x1b4, 0x400),
        (0x1c4, crate::DATA_CHARACTERISTICS),
    ] {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    let mut words = |offset: usize, values: &[u32]| {
        for (index, value) in values.iter().enumerate() {
            let start = 0x400 + offset + index * 4;
            bytes[start..start + 4].copy_from_slice(&value.to_le_bytes());
        }
    };
    words(0, &[0, 0, 0, 0x0040_2080, 0x0040_2040]);
    words(0x20, &[0, 8, 0, 0x0040_2080, 0x0040_2040]);
    words(0x40, &[0, 3, 3, 0x0040_2060]);
    words(0x60, &[0x0040_2100, 0x0040_2120, 0x0040_2140]);
    words(0x80, &[0x0040_2200, 0]);
    words(0xa0, &[0x0040_2200, 0]);
    words(0xc0, &[0x0040_2200, 0]);
    words(0x100, &[0x0040_2080, 2, 0, u32::MAX, 0, 0]);
    words(0x120, &[0x0040_20a0, 0, 0, u32::MAX, 0, 0]);
    words(0x140, &[0x0040_20c0, 0, 4, 8, 4, 0]);
    words(
        0x180,
        &[
            0x0040_2000,
            0x0040_1020,
            0x0040_1030,
            0x0040_1020,
            0x0040_2020,
            0x0040_1030,
            0,
        ],
    );
    for (offset, name) in [
        (0x488, b".?AVDerived@@\0".as_slice()),
        (0x4a8, b".?AVBaseA@@\0".as_slice()),
        (0x4c8, b".?AVBaseV@@\0".as_slice()),
    ] {
        bytes[offset..offset + name.len()].copy_from_slice(name);
    }
    bytes
}
