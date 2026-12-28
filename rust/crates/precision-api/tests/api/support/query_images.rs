//! Small images whose references, functions and strings the query tests address.

use precision_fixtures::{SMALL_IMAGE_TEXT_ADDRESS, small_image_with_code};

/// The call through the slot of the reference image.
pub(crate) const SLOT_CALL: u64 = SMALL_IMAGE_TEXT_ADDRESS;
/// Its direct call.
pub(crate) const DIRECT_CALL: u64 = SMALL_IMAGE_TEXT_ADDRESS + 6;
/// Its push of the address of the slot.
pub(crate) const IMMEDIATE_PUSH: u64 = SMALL_IMAGE_TEXT_ADDRESS + 11;
/// The return that ends its first function.
pub(crate) const PLAIN_RETURN: u64 = SMALL_IMAGE_TEXT_ADDRESS + 16;
/// The function the direct call reaches.
pub(crate) const CALLEE: u64 = SMALL_IMAGE_TEXT_ADDRESS + 0x20;
/// A mapped address that nothing decodes and no function holds.
pub(crate) const UNDECODED: u64 = SMALL_IMAGE_TEXT_ADDRESS + 0x40;
/// A mapped address that holds no code: the pointer slot.
pub(crate) const SLOT: u64 = SMALL_IMAGE_TEXT_ADDRESS + 0x80;
/// An address beyond every image of this module.
pub(crate) const OUTSIDE: u64 = 0x0050_0000;

fn little_endian(address: u64) -> [u8; 4] {
    u32::try_from(address).unwrap().to_le_bytes()
}

/// The displacement of a near transfer whose instruction ends at `next` and reaches `target`.
fn displacement(next: u64, target: u64) -> [u8; 4] {
    i32::try_from(i64::try_from(target).unwrap() - i64::try_from(next).unwrap())
        .unwrap()
        .to_le_bytes()
}

/// A call through a slot, a direct call, a push of the slot and a return; the callee returns.
pub(crate) fn reference_code() -> Vec<u8> {
    let mut code = vec![0; 0x100];
    code[..2].copy_from_slice(&[0xff, 0x15]);
    code[2..6].copy_from_slice(&little_endian(SLOT));
    code[6] = 0xe8;
    code[7..11].copy_from_slice(&displacement(IMMEDIATE_PUSH, CALLEE));
    code[11] = 0x68;
    code[12..16].copy_from_slice(&little_endian(SLOT));
    code[16] = 0xc3;
    code[0x20] = 0xc3;
    code
}

/// The image of [`reference_code`].
pub(crate) fn reference_image() -> Vec<u8> {
    small_image_with_code(&reference_code())
}

/// The call through a register, the direct call of the register image and its two callees.
pub(crate) const REGISTER_CALL: u64 = SMALL_IMAGE_TEXT_ADDRESS;
pub(crate) const REGISTER_DIRECT_CALL: u64 = SMALL_IMAGE_TEXT_ADDRESS + 2;
pub(crate) const FIRST_CALLEE: u64 = SMALL_IMAGE_TEXT_ADDRESS + 0x20;
pub(crate) const SECOND_CALLEE: u64 = SMALL_IMAGE_TEXT_ADDRESS + 0x30;

/// `call eax`, a direct call of the first callee and a return.
pub(crate) fn register_call_image() -> Vec<u8> {
    let mut code = vec![0; 0x100];
    code[..2].copy_from_slice(&[0xff, 0xd0]);
    code[2] = 0xe8;
    code[3..7].copy_from_slice(&displacement(REGISTER_DIRECT_CALL + 5, FIRST_CALLEE));
    code[7] = 0xc3;
    code[0x20] = 0xc3;
    code[0x30] = 0xc3;
    small_image_with_code(&code)
}

/// A call of an address outside the image and a return.
pub(crate) fn outside_call_image() -> Vec<u8> {
    let mut code = vec![0; 0x10];
    code[0] = 0xe8;
    code[1..5].copy_from_slice(&displacement(SMALL_IMAGE_TEXT_ADDRESS + 5, OUTSIDE));
    code[5] = 0xc3;
    small_image_with_code(&code)
}

/// Instructions that push `count` strings, five characters each, then return.
///
/// Each string takes eight bytes, so its bytes read as UTF-16 end before the minimum length.
pub(crate) fn many_strings_image(count: usize) -> Vec<u8> {
    const PUSH: usize = 5;
    const SLOT_BYTES: usize = 8;
    let first = (count * PUSH + 1).next_multiple_of(SLOT_BYTES);
    let mut code = vec![0; first + count * SLOT_BYTES];
    for index in 0..count {
        let offset = first + index * SLOT_BYTES;
        code[index * PUSH] = 0x68;
        code[index * PUSH + 1..(index + 1) * PUSH]
            .copy_from_slice(&little_endian(SMALL_IMAGE_TEXT_ADDRESS + offset as u64));
        code[offset..offset + 5].copy_from_slice(format!("a{index:04}").as_bytes());
    }
    code[count * PUSH] = 0xc3;
    small_image_with_code(&code)
}

/// The address every push of [`many_pushes_image`] carries.
pub(crate) const PUSHED: u64 = SMALL_IMAGE_TEXT_ADDRESS + 0x4000;

/// `count` pushes of one address, then a return.
pub(crate) fn many_pushes_image(count: usize) -> Vec<u8> {
    const PUSH: usize = 5;
    let mut code = vec![0; 0x4100];
    for index in 0..count {
        code[index * PUSH] = 0x68;
        code[index * PUSH + 1..(index + 1) * PUSH].copy_from_slice(&little_endian(PUSHED));
    }
    code[count * PUSH] = 0xc3;
    small_image_with_code(&code)
}
