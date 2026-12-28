use iced_x86::{Instruction, Mnemonic, OpKind};
use precision_decoder::X86Register32;

pub(super) fn pushed_register_of(instruction: &Instruction) -> Option<X86Register32> {
    if instruction.mnemonic() == Mnemonic::Enter {
        return Some(X86Register32::Ebp);
    }
    whole_register_of(instruction, Mnemonic::Push)
}

pub(super) fn popped_register_of(instruction: &Instruction) -> Option<X86Register32> {
    whole_register_of(instruction, Mnemonic::Pop)
}

/// Whether the instruction saves the eight general-purpose registers whole.
pub(super) fn pushes_every_register(instruction: &Instruction) -> bool {
    instruction.mnemonic() == Mnemonic::Pushad
}

fn whole_register_of(instruction: &Instruction, mnemonic: Mnemonic) -> Option<X86Register32> {
    if instruction.mnemonic() != mnemonic || instruction.op0_kind() != OpKind::Register {
        return None;
    }
    super::register32(instruction.op0_register())
}

#[cfg(test)]
mod tests {
    use iced_x86::{Decoder, DecoderOptions};
    use precision_decoder::X86Register32;

    use super::{popped_register_of, pushed_register_of, pushes_every_register};

    #[test]
    fn only_the_wide_form_saves_every_register_whole() {
        for (bytes, expected) in [
            (&[0x60][..], true),
            (&[0x66, 0x60], false),
            (&[0x9c], false),
        ] {
            let instruction = Decoder::new(32, bytes, DecoderOptions::NONE).decode();
            assert_eq!(
                pushes_every_register(&instruction),
                expected,
                "{bytes:02x?}"
            );
        }
    }

    #[test]
    fn only_a_whole_register_moves_between_the_stack_and_a_register() {
        for (bytes, pushed, popped) in [
            (&[0x55][..], Some(X86Register32::Ebp), None),
            (&[0xc8, 0x10, 0, 0], Some(X86Register32::Ebp), None),
            (&[0x59], None, Some(X86Register32::Ecx)),
            (&[0x66, 0x55], None, None),
            (&[0xff, 0x75, 0x08], None, None),
            (&[0x8f, 0x45, 0x08], None, None),
        ] {
            let instruction = Decoder::new(32, bytes, DecoderOptions::NONE).decode();
            assert_eq!(pushed_register_of(&instruction), pushed, "{bytes:02x?}");
            assert_eq!(popped_register_of(&instruction), popped, "{bytes:02x?}");
        }
    }
}
