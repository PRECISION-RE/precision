use precision_binary_model::VirtualAddress;
use precision_decoder::{DecodeError, DecodedInstruction, Decoder, InstructionLength, Mnemonic};
use yaxpeax_arch::LengthedInstruction;
use yaxpeax_x86::protected_mode::{DecodeError as LibraryError, InstDecoder};

use crate::operands::operands_of;

/// The decoder over `yaxpeax-x86` for 32-bit code, decoding every extension the library knows.
#[derive(Debug, Default, Clone, Copy)]
pub struct YaxpeaxDecoder;

impl Decoder for YaxpeaxDecoder {
    fn name(&self) -> &'static str {
        "yaxpeax-x86"
    }

    fn decode(
        &self,
        bytes: &[u8],
        _address: VirtualAddress,
    ) -> Result<DecodedInstruction, DecodeError> {
        if bytes.is_empty() {
            return Err(DecodeError::NoBytes);
        }
        let instruction =
            InstDecoder::default()
                .decode_slice(bytes)
                .map_err(|error| match error {
                    LibraryError::ExhaustedInput => DecodeError::Truncated,
                    _ => DecodeError::Invalid,
                })?;
        let length = u8::try_from(instruction.len().to_const())
            .ok()
            .and_then(InstructionLength::new)
            .ok_or(DecodeError::Invalid)?;
        let mnemonic =
            Mnemonic::new(&instruction.opcode().to_string()).map_err(|_| DecodeError::Invalid)?;
        Ok(DecodedInstruction::builder()
            .typed(
                precision_decoder::TypedInstruction::builder()
                    .length(length)
                    .build(),
            )
            .mnemonic(mnemonic)
            .operands(operands_of(&instruction)?)
            .build())
    }
}
