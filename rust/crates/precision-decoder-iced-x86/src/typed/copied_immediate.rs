use iced_x86::{Instruction, Mnemonic, OpKind};

pub(super) fn copied_immediate_of(instruction: &Instruction) -> Option<u32> {
    let kind = match instruction.mnemonic() {
        Mnemonic::Mov => instruction.op1_kind(),
        Mnemonic::Push => instruction.op0_kind(),
        _ => return None,
    };
    (kind == OpKind::Immediate32).then(|| instruction.immediate32())
}

#[cfg(test)]
mod tests {
    use iced_x86::{Decoder, DecoderOptions};

    use super::copied_immediate_of;

    fn immediate_of(bytes: &[u8]) -> Option<u32> {
        copied_immediate_of(&Decoder::new(32, bytes, DecoderOptions::NONE).decode())
    }

    #[test]
    fn a_value_moved_to_a_register_to_memory_or_to_the_stack_is_copied() {
        for bytes in [
            &[0x68, 0x00, 0x10, 0x40, 0x00][..],
            &[0xb8, 0x00, 0x10, 0x40, 0x00],
            &[0xc7, 0x40, 0x04, 0x00, 0x10, 0x40, 0x00],
            &[0xc7, 0x05, 0x00, 0x20, 0x40, 0x00, 0x00, 0x10, 0x40, 0x00],
        ] {
            assert_eq!(immediate_of(bytes), Some(0x0040_1000), "{bytes:02x?}");
        }
    }

    #[test]
    fn an_operand_of_a_computation_and_a_short_immediate_are_not_copied_addresses() {
        for bytes in [
            &[0x3d, 0x00, 0x10, 0x40, 0x00][..],
            &[0x05, 0x00, 0x10, 0x40, 0x00],
            &[0x6a, 0x10],
            &[0x66, 0xb8, 0x00, 0x10],
        ] {
            assert_eq!(immediate_of(bytes), None, "{bytes:02x?}");
        }
    }
}
