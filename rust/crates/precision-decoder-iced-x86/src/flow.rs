use iced_x86::{FlowControl, Instruction, MemorySize, Mnemonic, OpKind, Register};
use precision_binary_model::VirtualAddress;
use precision_decoder::{AddressOperand, AddressOperandKind};
use precision_decoder::{ControlFlow, PointerWidth};

/// Address evidence from absolute memory operands and full-width immediates.
pub(crate) fn addresses_of(instruction: &Instruction) -> Vec<AddressOperand> {
    let mut addresses = Vec::new();
    for kind in instruction.op_kinds() {
        let candidate = match kind {
            OpKind::Memory
                if instruction.memory_base() == Register::None
                    && instruction.memory_index() == Register::None
                    && !matches!(instruction.memory_segment(), Register::FS | Register::GS) =>
            {
                Some((
                    instruction.memory_displacement64(),
                    AddressOperandKind::Memory,
                ))
            }
            OpKind::Immediate32 => Some((
                u64::from(instruction.immediate32()),
                AddressOperandKind::Immediate,
            )),
            _ => None,
        };
        if let Some((address, kind)) = candidate {
            addresses.push(
                AddressOperand::builder()
                    .address(VirtualAddress::new(address))
                    .kind(kind)
                    .build(),
            );
        }
    }
    addresses
}

/// Typed transfer; segmented destinations require runtime segment state.
pub(crate) fn flow_of(instruction: &Instruction) -> Option<ControlFlow> {
    let target = VirtualAddress::new(instruction.near_branch_target());
    let far = matches!(
        instruction.op0_kind(),
        OpKind::FarBranch16 | OpKind::FarBranch32
    );
    if far || instruction.is_call_far_indirect() || instruction.is_jmp_far_indirect() {
        return Some(ControlFlow::FarTransfer);
    }
    Some(match instruction.flow_control() {
        FlowControl::Next => ControlFlow::Next,
        FlowControl::UnconditionalBranch => ControlFlow::DirectJump(target),
        FlowControl::ConditionalBranch => ControlFlow::ConditionalBranch(target),
        FlowControl::Call
            if matches!(
                instruction.op0_kind(),
                OpKind::NearBranch16 | OpKind::NearBranch32 | OpKind::NearBranch64
            ) =>
        {
            ControlFlow::DirectCall(target)
        }
        FlowControl::Call | FlowControl::Interrupt => ControlFlow::Interrupt,
        FlowControl::IndirectCall => ControlFlow::IndirectCall(pointer_slot(instruction)),
        FlowControl::IndirectBranch => ControlFlow::IndirectJump(pointer_slot(instruction)),
        FlowControl::Return => ControlFlow::Return,
        FlowControl::Exception => ControlFlow::Exception,
        FlowControl::XbeginXabortXend => match instruction.mnemonic() {
            Mnemonic::Xbegin => ControlFlow::ConditionalBranch(target),
            Mnemonic::Xabort => ControlFlow::Exception,
            Mnemonic::Xend => ControlFlow::Next,
            _ => return None,
        },
    })
}

/// Absolute pointer slot; register-indexed and thread-segment operands remain unresolved.
fn pointer_slot(instruction: &Instruction) -> Option<VirtualAddress> {
    (instruction.op0_kind() == OpKind::Memory
        && instruction.memory_base() == Register::None
        && instruction.memory_index() == Register::None
        && !matches!(instruction.memory_segment(), Register::FS | Register::GS))
    .then(|| VirtualAddress::new(instruction.memory_displacement64()))
}

/// Near memory destination width, independent of address-size prefixes.
pub(crate) fn pointer_width_of(instruction: &Instruction) -> Option<PointerWidth> {
    if !matches!(
        flow_of(instruction),
        Some(ControlFlow::IndirectCall(_) | ControlFlow::IndirectJump(_))
    ) || instruction.op0_kind() != OpKind::Memory
    {
        return None;
    }
    match instruction.memory_size() {
        MemorySize::WordOffset => Some(PointerWidth::Bits16),
        MemorySize::DwordOffset => Some(PointerWidth::Bits32),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{ControlFlow, PointerWidth, VirtualAddress, flow_of, pointer_width_of};
    use iced_x86::{Decoder, DecoderOptions};

    #[test]
    fn operand_size_controls_near_pointer_width() {
        for (bytes, expected) in [
            (
                &[0xff, 0x15, 0, 0x20, 0x40, 0][..],
                Some(PointerWidth::Bits32),
            ),
            (
                &[0x66, 0xff, 0x15, 0, 0x20, 0x40, 0][..],
                Some(PointerWidth::Bits16),
            ),
            (&[0xff, 0xd0][..], None),
            (&[0xff, 0x1d, 0, 0x20, 0x40, 0][..], None),
        ] {
            let instruction =
                Decoder::with_ip(32, bytes, 0x0040_1000, DecoderOptions::NONE).decode();
            assert_eq!(pointer_width_of(&instruction), expected);
        }
    }

    #[test]
    fn relative_targets_wrap_in_the_x86_address_space() {
        let instruction = Decoder::with_ip(
            32,
            &[0xe8, 0xfc, 0xff, 0xff, 0xff],
            0xffff_fffe,
            DecoderOptions::NONE,
        )
        .decode();
        assert_eq!(
            flow_of(&instruction),
            Some(ControlFlow::DirectCall(VirtualAddress::new(0xffff_ffff)))
        );
    }

    #[test]
    fn a_pointer_slot_is_not_a_direct_call_target() {
        let instruction = Decoder::with_ip(
            32,
            &[0xff, 0x15, 0x00, 0x20, 0x40, 0x00],
            0x0040_1000,
            DecoderOptions::NONE,
        )
        .decode();
        assert_eq!(
            flow_of(&instruction),
            Some(ControlFlow::IndirectCall(Some(VirtualAddress::new(
                0x0040_2000
            ))))
        );
    }

    #[test]
    fn thread_segment_addresses_are_not_image_pointer_slots() {
        let instruction = Decoder::with_ip(
            32,
            &[0x64, 0xff, 0x15, 0x00, 0x20, 0x40, 0x00],
            0x0040_1000,
            DecoderOptions::NONE,
        )
        .decode();
        assert_eq!(flow_of(&instruction), Some(ControlFlow::IndirectCall(None)));
    }

    #[test]
    fn system_transitions_do_not_invent_a_near_target() {
        for bytes in [[0x0f, 0x34], [0x0f, 0x05]] {
            let instruction =
                Decoder::with_ip(32, &bytes, 0x0040_1000, DecoderOptions::NONE).decode();
            assert_eq!(flow_of(&instruction), Some(ControlFlow::Interrupt));
        }
    }

    #[test]
    fn far_pointer_calls_require_segment_state() {
        for bytes in [
            &[0x9a, 0x00, 0x20, 0x40, 0x00, 0x08, 0x00][..],
            &[0xff, 0x1d, 0x00, 0x20, 0x40, 0x00][..],
            &[0xff, 0x2d, 0x00, 0x20, 0x40, 0x00][..],
        ] {
            let instruction =
                Decoder::with_ip(32, bytes, 0x0040_1000, DecoderOptions::NONE).decode();
            assert_eq!(flow_of(&instruction), Some(ControlFlow::FarTransfer));
        }
    }
}
