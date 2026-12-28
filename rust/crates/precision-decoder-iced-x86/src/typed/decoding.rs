use iced_x86::{Decoder as IcedLibrary, DecoderError, DecoderOptions, Instruction};
use precision_binary_model::VirtualAddress;
use precision_decoder::{DecodeError, InstructionByteFields, InstructionLength};

use crate::constants::PROTECTED_MODE_BITNESS;

pub(crate) fn decode(bytes: &[u8], address: VirtualAddress) -> Result<Instruction, DecodeError> {
    decode_with_fields(bytes, address).map(|(instruction, _)| instruction)
}

pub(crate) fn decode_with_fields(
    bytes: &[u8],
    address: VirtualAddress,
) -> Result<(Instruction, InstructionByteFields), DecodeError> {
    if bytes.is_empty() {
        return Err(DecodeError::NoBytes);
    }
    let mut library = IcedLibrary::with_ip(
        PROTECTED_MODE_BITNESS,
        bytes,
        address.get(),
        DecoderOptions::NONE,
    );
    let instruction = library.decode();
    if instruction.is_invalid() {
        return Err(match library.last_error() {
            DecoderError::NoMoreBytes => DecodeError::Truncated,
            _ => DecodeError::Invalid,
        });
    }
    let length = u8::try_from(instruction.len())
        .ok()
        .and_then(InstructionLength::new)
        .ok_or(DecodeError::Invalid)?;
    let fields = super::encoding::fields_of(library.get_constant_offsets(&instruction), length)?;
    Ok((instruction, fields))
}
