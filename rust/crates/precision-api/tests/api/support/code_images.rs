//! Small images whose functions the code view tests read.

use precision_fixtures::{SMALL_IMAGE_TEXT_ADDRESS, small_image_with_code};

/// Size of the code section of the images of this module.
const CODE_BYTES: usize = 0x100;

/// The two functions of [`shared_tail_image`] and the tail both branch to.
pub(crate) const FIRST_OF_TWO: u64 = SMALL_IMAGE_TEXT_ADDRESS + 0x10;
pub(crate) const SECOND_OF_TWO: u64 = SMALL_IMAGE_TEXT_ADDRESS + 0x20;
pub(crate) const SHARED_TAIL: u64 = SMALL_IMAGE_TEXT_ADDRESS + 0x30;

/// A start that calls two functions, each testing a register and branching to one tail when it is zero.
pub(crate) fn shared_tail_image() -> Vec<u8> {
    let mut code = vec![0xcc; CODE_BYTES];
    let mut put = |offset: usize, bytes: &[u8]| {
        code[offset..offset + bytes.len()].copy_from_slice(bytes);
    };
    // call 0x10, call 0x20, ret
    put(0x00, &[0xe8, 0x0b, 0, 0, 0, 0xe8, 0x16, 0, 0, 0, 0xc3]);
    // test eax, eax; je 0x30; ret
    put(0x10, &[0x85, 0xc0, 0x74, 0x1c, 0xc3]);
    // test ecx, ecx; je 0x30; ret
    put(0x20, &[0x85, 0xc9, 0x74, 0x0c, 0xc3]);
    // xor eax, eax; ret
    put(0x30, &[0x33, 0xc0, 0xc3]);
    small_image_with_code(&code)
}

/// Where the string of [`string_image`] stands.
pub(crate) const TEXT_STRING: u64 = SMALL_IMAGE_TEXT_ADDRESS + 0x40;
/// The function [`string_image`] calls.
pub(crate) const STRING_CALLEE: u64 = SMALL_IMAGE_TEXT_ADDRESS + 0x20;

/// A push of the address of `renderer`, a call and a return; the callee returns.
pub(crate) fn string_image() -> Vec<u8> {
    let mut code = vec![0; CODE_BYTES];
    let mut put = |offset: usize, bytes: &[u8]| {
        code[offset..offset + bytes.len()].copy_from_slice(bytes);
    };
    let text = u32::try_from(TEXT_STRING).unwrap().to_le_bytes();
    put(0x00, &[0x68]);
    put(0x01, &text);
    // call 0x20, ret
    put(0x05, &[0xe8, 0x16, 0, 0, 0, 0xc3]);
    put(0x20, &[0xc3]);
    put(0x40, b"renderer\0");
    small_image_with_code(&code)
}
