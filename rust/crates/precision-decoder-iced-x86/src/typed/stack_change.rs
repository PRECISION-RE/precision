use iced_x86::{Instruction, Mnemonic, OpKind, Register};
use precision_decoder::StackChange;

pub(super) fn stack_change_of(instruction: &Instruction) -> Option<StackChange> {
    let writes_pointer = instruction.op0_kind() == OpKind::Register
        && instruction.op0_register() == Register::ESP
        && !matches!(
            instruction.mnemonic(),
            Mnemonic::Push | Mnemonic::Cmp | Mnemonic::Test
        );
    if !writes_pointer {
        return match instruction.mnemonic() {
            Mnemonic::Leave => Some(StackChange::ClosesFrame),
            Mnemonic::Call | Mnemonic::Ret | Mnemonic::Retf => None,
            _ => {
                let released = instruction.stack_pointer_increment();
                (released != 0).then_some(StackChange::Takes(released.wrapping_neg()))
            }
        };
    }
    let is_plain_address =
        instruction.op1_kind() == OpKind::Memory && instruction.memory_index() == Register::None;
    match instruction.mnemonic() {
        Mnemonic::Add => {
            immediate(instruction).map(|released| StackChange::Takes(released.wrapping_neg()))
        }
        Mnemonic::Sub => immediate(instruction).map(StackChange::Takes),
        Mnemonic::Mov
            if instruction.op1_kind() == OpKind::Register
                && instruction.op1_register() == Register::EBP =>
        {
            Some(StackChange::FrameAddress(0))
        }
        Mnemonic::Lea if is_plain_address => {
            let displacement = instruction.memory_displacement32().cast_signed();
            match instruction.memory_base() {
                Register::ESP => Some(StackChange::Takes(displacement.wrapping_neg())),
                Register::EBP => Some(StackChange::FrameAddress(displacement)),
                _ => None,
            }
        }
        _ => None,
    }
}

fn immediate(instruction: &Instruction) -> Option<i32> {
    match instruction.op1_kind() {
        OpKind::Immediate32 => Some(instruction.immediate32().cast_signed()),
        OpKind::Immediate8to32 => Some(instruction.immediate8to32()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use iced_x86::{Decoder, DecoderOptions};
    use precision_decoder::StackChange::{ClosesFrame, FrameAddress, Takes};

    use super::stack_change_of;

    #[test]
    fn each_fixed_form_states_its_change_and_the_others_state_none() {
        for (bytes, change) in [
            (&[0x55][..], Some(Takes(4))),
            (&[0x68, 0, 0, 0, 0], Some(Takes(4))),
            (&[0x54], Some(Takes(4))),
            (&[0x59], Some(Takes(-4))),
            (&[0x60], Some(Takes(32))),
            (&[0xc8, 0x10, 0, 0], Some(Takes(20))),
            (&[0x83, 0xec, 0x18], Some(Takes(24))),
            (&[0x83, 0xc4, 0x18], Some(Takes(-24))),
            (&[0x81, 0xc4, 0xe8, 0xff, 0xff, 0xff], Some(Takes(24))),
            (&[0x8d, 0x64, 0x24, 0x08], Some(Takes(-8))),
            (&[0x8b, 0xe5], Some(FrameAddress(0))),
            (&[0x8d, 0x65, 0xf4], Some(FrameAddress(-12))),
            (&[0xc9], Some(ClosesFrame)),
            (&[0x5c], None),
            (&[0x83, 0xe4, 0xf8], None),
            (&[0x8b, 0xe0], None),
            (&[0x8b, 0xc4], None),
            (&[0x3b, 0xe0], None),
            (&[0xe8, 0, 0, 0, 0], None),
            (&[0xc2, 0x08, 0], None),
        ] {
            let instruction = Decoder::new(32, bytes, DecoderOptions::NONE).decode();
            assert_eq!(stack_change_of(&instruction), change, "{bytes:02x?}");
        }
    }
}
