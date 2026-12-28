use crate::{SMALL_IMAGE_TEXT_ADDRESS, small_image};

/// PE32 with a guarded three-slot switch, duplicate targets and a case-only call.
#[must_use]
pub fn switch_image() -> Vec<u8> {
    let mut bytes = small_image();
    bytes[0x200..].fill(0xcc);
    let table = u32::try_from(SMALL_IMAGE_TEXT_ADDRESS + 0x80).unwrap();
    bytes[0x200..0x205].copy_from_slice(&[0x83, 0xf8, 2, 0x77, 0x3b]);
    bytes[0x205..0x208].copy_from_slice(&[0xff, 0x24, 0x85]);
    bytes[0x208..0x20c].copy_from_slice(&table.to_le_bytes());
    bytes[0x220..0x226].copy_from_slice(&[0xe8, 0x2b, 0, 0, 0, 0xc3]);
    bytes[0x230] = 0xc3;
    bytes[0x240] = 0xc3;
    bytes[0x250] = 0xc3;
    for (index, offset) in [0x20, 0x30, 0x20].into_iter().enumerate() {
        let target = u32::try_from(SMALL_IMAGE_TEXT_ADDRESS + offset).unwrap();
        bytes[0x280 + index * 4..0x284 + index * 4].copy_from_slice(&target.to_le_bytes());
    }
    bytes
}
