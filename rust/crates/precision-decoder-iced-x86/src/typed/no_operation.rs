use iced_x86::{Instruction, Mnemonic, OpKind, Register};

/// Whether the instruction only takes room, in a form compilers and assemblers use for alignment.
pub(super) fn is_no_operation(instruction: &Instruction) -> bool {
    match instruction.mnemonic() {
        Mnemonic::Nop => true,
        Mnemonic::Mov | Mnemonic::Xchg => {
            instruction.op0_kind() == OpKind::Register
                && instruction.op1_kind() == OpKind::Register
                && instruction.op0_register() == instruction.op1_register()
        }
        Mnemonic::Lea => {
            instruction.memory_base() == instruction.op0_register()
                && instruction.memory_index() == Register::None
                && instruction.memory_displacement32() == 0
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use iced_x86::{Decoder, DecoderOptions};

    use super::is_no_operation;

    #[test]
    fn alignment_forms_have_no_effect_and_their_neighbours_do() {
        for (bytes, expected) in [
            (&[0x90][..], true),
            (&[0x66, 0x90], true),
            (&[0x0f, 0x1f, 0x40, 0x00], true),
            (&[0x8b, 0xff], true),
            (&[0x8d, 0x49, 0x00], true),
            (&[0x8d, 0xa4, 0x24, 0, 0, 0, 0], true),
            (&[0x8b, 0xf9], false),
            (&[0x8d, 0x49, 0x01], false),
            (&[0x8d, 0x4a, 0x00], false),
            (&[0x55], false),
        ] {
            let instruction = Decoder::new(32, bytes, DecoderOptions::NONE).decode();
            assert_eq!(is_no_operation(&instruction), expected, "{bytes:02x?}");
        }
    }
}
