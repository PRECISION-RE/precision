use iced_x86::{Instruction, Mnemonic, OpKind};
use precision_decoder::RegisterCopy;

pub(super) fn register_copy_of(instruction: &Instruction) -> Option<RegisterCopy> {
    if instruction.mnemonic() != Mnemonic::Mov
        || instruction.op0_kind() != OpKind::Register
        || instruction.op1_kind() != OpKind::Register
    {
        return None;
    }
    Some(
        RegisterCopy::builder()
            .destination(super::register32(instruction.op0_register())?)
            .source(super::register32(instruction.op1_register())?)
            .build(),
    )
}

#[cfg(test)]
mod tests {
    use iced_x86::{Decoder, DecoderOptions};
    use precision_binary_model::X86Register32;
    use precision_decoder::RegisterCopy;

    use super::register_copy_of;

    fn copy_of(bytes: &[u8]) -> Option<RegisterCopy> {
        register_copy_of(&Decoder::new(32, bytes, DecoderOptions::NONE).decode())
    }

    #[test]
    fn only_a_full_width_register_move_is_a_copy() {
        assert_eq!(
            copy_of(&[0x8b, 0xf1]),
            Some(
                RegisterCopy::builder()
                    .destination(X86Register32::Esi)
                    .source(X86Register32::Ecx)
                    .build()
            )
        );
        for bytes in [
            &[0x66, 0x8b, 0xf1][..],
            &[0x8a, 0xc1],
            &[0x8b, 0x01],
            &[0x03, 0xf1],
        ] {
            assert_eq!(copy_of(bytes), None);
        }
    }
}
