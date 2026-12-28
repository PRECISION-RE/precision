use precision_binary_model::VirtualAddress;
use precision_decoder::{DecodeError, DecodedInstruction, Decoder, Mnemonic, TypedInstruction};

use crate::operands::operands_of;

/// The decoder over `iced-x86` for 32-bit code.
#[derive(Debug, Default, Clone, Copy)]
pub struct IcedDecoder;

impl Decoder for IcedDecoder {
    fn name(&self) -> &'static str {
        "iced-x86"
    }

    fn probe_function_prologue(
        &self,
        bytes: &[u8],
        address: VirtualAddress,
    ) -> Option<precision_decoder::FunctionPrologue> {
        crate::typed::prologue::probe(bytes, address)
    }

    fn decode_typed(
        &self,
        bytes: &[u8],
        address: VirtualAddress,
    ) -> Result<TypedInstruction, DecodeError> {
        let (instruction, fields) = crate::typed::decode_with_fields(bytes, address)?;
        crate::typed::typed_instruction_of(&instruction, fields)
    }

    fn decode(
        &self,
        bytes: &[u8],
        address: VirtualAddress,
    ) -> Result<DecodedInstruction, DecodeError> {
        let (instruction, fields) = crate::typed::decode_with_fields(bytes, address)?;
        let mnemonic = Mnemonic::new(&format!("{:?}", instruction.mnemonic()))
            .map_err(|_| DecodeError::Invalid)?;
        Ok(DecodedInstruction::builder()
            .typed(crate::typed::typed_instruction_of(&instruction, fields)?)
            .mnemonic(mnemonic)
            .operands(operands_of(&instruction)?)
            .address_operands(crate::flow::addresses_of(&instruction))
            .build())
    }
}
