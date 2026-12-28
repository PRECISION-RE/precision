use iced_x86::{Instruction, MemorySize, Mnemonic, OpKind, Register};
use precision_binary_model::VirtualAddress;
use precision_decoder::{PointerWidth, SwitchInstruction, UnsignedCondition};

use crate::{
    constants::{X86_BYTE_SCALE, X86_POINTER_BYTES},
    typed::{memory_place, register_part, register32},
};

/// Instruction forms whose operands establish an unsigned indexed jump bound or index.
pub(crate) fn switch_instruction_of(instruction: &Instruction) -> Option<SwitchInstruction> {
    if instruction.mnemonic() == Mnemonic::Cmp && instruction.op0_kind() == OpKind::Memory {
        return Some(SwitchInstruction::CompareMemory {
            bound: whole_immediate(instruction)?,
            place: memory_place(instruction)?,
        });
    }
    if instruction.mnemonic() == Mnemonic::Cmp && instruction.op0_kind() == OpKind::Register {
        let Some(register) = register32(instruction.op0_register()) else {
            return compared_part(instruction);
        };
        let bound = match instruction.op1_kind() {
            OpKind::Immediate32 => instruction.immediate32(),
            OpKind::Immediate8to32 => instruction.immediate8to32().cast_unsigned(),
            OpKind::Register => {
                return register32(instruction.op1_register()).map(|right| {
                    SwitchInstruction::CompareRegisters {
                        left: register,
                        right,
                    }
                });
            }
            _ => return None,
        };
        return Some(SwitchInstruction::Compare { register, bound });
    }
    if instruction.mnemonic() == Mnemonic::And && instruction.op0_kind() == OpKind::Register {
        let register = register32(instruction.op0_register())?;
        let mask = match instruction.op1_kind() {
            OpKind::Immediate32 => instruction.immediate32(),
            OpKind::Immediate8to32 => instruction.immediate8to32().cast_unsigned(),
            _ => return None,
        };
        return is_low_bit_mask(mask).then_some(SwitchInstruction::Mask { register, mask });
    }
    if instruction.mnemonic() == Mnemonic::Neg && instruction.op0_kind() == OpKind::Register {
        return register32(instruction.op0_register())
            .map(|register| SwitchInstruction::Negate { register });
    }
    if instruction.mnemonic() == Mnemonic::Movzx {
        return byte_index_load(instruction);
    }
    let condition = match instruction.mnemonic() {
        Mnemonic::Ja => Some(UnsignedCondition::Above),
        Mnemonic::Jae => Some(UnsignedCondition::AboveOrEqual),
        Mnemonic::Jb => Some(UnsignedCondition::Below),
        Mnemonic::Jbe => Some(UnsignedCondition::BelowOrEqual),
        _ => None,
    };
    if let Some(condition) = condition {
        return Some(SwitchInstruction::Guard {
            condition,
            target: VirtualAddress::new(instruction.near_branch_target()),
        });
    }
    if matches!(
        instruction.mnemonic(),
        Mnemonic::Jg | Mnemonic::Jge | Mnemonic::Jl | Mnemonic::Jle
    ) {
        return Some(SwitchInstruction::SignedGuard);
    }
    if instruction.mnemonic() != Mnemonic::Jmp
        || crate::flow::pointer_width_of(instruction) != Some(PointerWidth::Bits32)
        || instruction.memory_base() != Register::None
        || instruction.memory_index_scale() != X86_POINTER_BYTES
        || instruction.segment_prefix() != Register::None
    {
        return None;
    }
    Some(SwitchInstruction::Dispatch {
        index: register32(instruction.memory_index())?,
        table: VirtualAddress::new(instruction.memory_displacement64()),
    })
}

/// The low bytes of a register that are compared with an immediate.
fn compared_part(instruction: &Instruction) -> Option<SwitchInstruction> {
    Some(SwitchInstruction::ComparePart {
        part: register_part(instruction.op0_register())?,
        bound: whole_immediate(instruction)?,
    })
}

/// The immediate as an unsigned number of the width of the operand it is compared with.
fn whole_immediate(instruction: &Instruction) -> Option<u32> {
    Some(match instruction.op1_kind() {
        OpKind::Immediate8 => u32::from(instruction.immediate8()),
        OpKind::Immediate16 => u32::from(instruction.immediate16()),
        OpKind::Immediate8to16 => u32::from(instruction.immediate8to16().cast_unsigned()),
        OpKind::Immediate32 => instruction.immediate32(),
        OpKind::Immediate8to32 => instruction.immediate8to32().cast_unsigned(),
        _ => return None,
    })
}

/// Whether the immediate is `2^k - 1` for some `k` from zero to the full operand width.
fn is_low_bit_mask(mask: u32) -> bool {
    (u64::from(mask) + 1).is_power_of_two()
}

/// A zero-extending byte load from an absolute table, addressed by a full-width index register.
///
/// The address is either a scaled index with no base, or a register base with no index.
/// The scale of one is the table step.
fn byte_index_load(instruction: &Instruction) -> Option<SwitchInstruction> {
    if instruction.op0_kind() != OpKind::Register
        || instruction.op1_kind() != OpKind::Memory
        || instruction.memory_size() != MemorySize::UInt8
        || instruction.segment_prefix() != Register::None
    {
        return None;
    }
    let index = match (instruction.memory_base(), instruction.memory_index()) {
        (Register::None, index) if index != Register::None => {
            (instruction.memory_index_scale() == X86_BYTE_SCALE).then_some(index)?
        }
        (base, Register::None) if base != Register::None => base,
        _ => return None,
    };
    Some(SwitchInstruction::ByteIndexLoad {
        destination: register32(instruction.op0_register())?,
        index: register32(index)?,
        table: VirtualAddress::new(instruction.memory_displacement64()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced_x86::{Decoder, DecoderOptions};
    use precision_decoder::{MemoryPlace, RegisterPart, ValueWidth, X86Register32};

    fn evidence(bytes: &[u8]) -> Option<SwitchInstruction> {
        switch_instruction_of(&Decoder::new(32, bytes, DecoderOptions::NONE).decode())
    }

    #[test]
    fn bounds_require_a_full_width_register_and_sign_extend_the_immediate() {
        assert_eq!(
            evidence(&[0x83, 0xf8, 0xff]),
            Some(SwitchInstruction::Compare {
                register: X86Register32::Eax,
                bound: u32::MAX,
            })
        );
    }

    #[test]
    fn a_comparison_of_low_bytes_of_a_register_names_them_and_keeps_the_unsigned_bound() {
        let part = |register, width, bound| {
            Some(SwitchInstruction::ComparePart {
                part: RegisterPart { register, width },
                bound,
            })
        };
        let (byte, word) = (ValueWidth::Byte, ValueWidth::Word);
        assert_eq!(evidence(&[0x3c, 2]), part(X86Register32::Eax, byte, 2));
        assert_eq!(
            evidence(&[0x80, 0xfa, 0xf0]),
            part(X86Register32::Edx, byte, 0xf0)
        );
        assert_eq!(
            evidence(&[0x66, 0x83, 0xf9, 0xff]),
            part(X86Register32::Ecx, word, 0xffff)
        );
        // cmp dh, 2
        assert_eq!(evidence(&[0x80, 0xfe, 2]), None);
    }

    #[test]
    fn a_comparison_of_bytes_in_memory_names_their_place() {
        let place = |base, displacement, width, bound| {
            Some(SwitchInstruction::CompareMemory {
                place: MemoryPlace {
                    base,
                    displacement,
                    width,
                },
                bound,
            })
        };
        // cmp byte [ecx], 2; cmp dword [ebp - 0x88], 0x10
        assert_eq!(
            evidence(&[0x80, 0x39, 2]),
            place(Some(X86Register32::Ecx), 0, ValueWidth::Byte, 2)
        );
        assert_eq!(
            evidence(&[0x83, 0xbd, 0x78, 0xff, 0xff, 0xff, 0x10]),
            place(Some(X86Register32::Ebp), -0x88, ValueWidth::Double, 0x10)
        );
        // cmp dword [ecx + eax], 2; cmp [ecx], eax
        assert_eq!(evidence(&[0x83, 0x3c, 0x01, 2]), None);
        assert_eq!(evidence(&[0x39, 0x01]), None);
    }

    #[test]
    fn a_comparison_of_two_full_width_registers_keeps_their_order() {
        assert_eq!(
            evidence(&[0x3b, 0xc1]),
            Some(SwitchInstruction::CompareRegisters {
                left: X86Register32::Eax,
                right: X86Register32::Ecx,
            })
        );
        assert_eq!(evidence(&[0x3a, 0xc1]), None);
        assert_eq!(evidence(&[0x3b, 0x01]), None);
    }

    #[test]
    fn dispatch_requires_absolute_scaled_full_width_memory_without_segment_override() {
        let jump = [0xff, 0x24, 0x85, 0, 0x10, 0x40, 0];
        assert_eq!(
            evidence(&jump),
            Some(SwitchInstruction::Dispatch {
                index: X86Register32::Eax,
                table: VirtualAddress::new(0x0040_1000),
            })
        );
        assert_eq!(evidence(&[0x66, 0xff, 0x24, 0x85, 0, 0x10, 0x40, 0]), None);
        assert_eq!(evidence(&[0x64, 0xff, 0x24, 0x85, 0, 0x10, 0x40, 0]), None);
        assert_eq!(evidence(&[0xff, 0x24, 0x45, 0, 0x10, 0x40, 0]), None);
        assert_eq!(evidence(&[0xff, 0x24, 0x80]), None);
        assert_eq!(evidence(&[0xff, 0xe0]), None);
    }

    #[test]
    fn unsigned_branch_conditions_remain_distinct() {
        for (opcode, condition) in [
            (0x77, UnsignedCondition::Above),
            (0x73, UnsignedCondition::AboveOrEqual),
            (0x72, UnsignedCondition::Below),
            (0x76, UnsignedCondition::BelowOrEqual),
        ] {
            assert!(matches!(evidence(&[opcode, 0]),
                Some(SwitchInstruction::Guard {condition: actual, ..}) if actual == condition));
        }
        for opcode in [0x7c, 0x7d, 0x7e, 0x7f] {
            assert_eq!(evidence(&[opcode, 0]), Some(SwitchInstruction::SignedGuard));
        }
        assert_eq!(evidence(&[0x74, 0]), None);
    }

    #[test]
    fn masks_are_admitted_only_when_the_immediate_is_two_to_the_k_minus_one() {
        assert_eq!(
            evidence(&[0x83, 0xe0, 0x0f]),
            Some(SwitchInstruction::Mask {
                register: X86Register32::Eax,
                mask: 0x0f,
            })
        );
        assert_eq!(
            evidence(&[0x25, 0xff, 0x00, 0x00, 0x00]),
            Some(SwitchInstruction::Mask {
                register: X86Register32::Eax,
                mask: 0xff,
            })
        );
        assert_eq!(
            evidence(&[0x83, 0xe0, 0xff]),
            Some(SwitchInstruction::Mask {
                register: X86Register32::Eax,
                mask: u32::MAX,
            })
        );
        assert_eq!(evidence(&[0x83, 0xe0, 0x0e]), None);
        assert_eq!(evidence(&[0x20, 0xc0]), None);
    }

    #[test]
    fn negation_is_admitted_for_a_full_width_register_only() {
        assert_eq!(
            evidence(&[0xf7, 0xd8]),
            Some(SwitchInstruction::Negate {
                register: X86Register32::Eax,
            })
        );
        assert_eq!(
            evidence(&[0xf7, 0xd9]),
            Some(SwitchInstruction::Negate {
                register: X86Register32::Ecx,
            })
        );
        assert_eq!(evidence(&[0xf6, 0xd8]), None);
    }

    #[test]
    fn byte_index_loads_admit_a_register_base_as_the_index_without_a_second_register() {
        assert_eq!(
            evidence(&[0x0f, 0xb6, 0x87, 0x00, 0x10, 0x40, 0x00]),
            Some(SwitchInstruction::ByteIndexLoad {
                destination: X86Register32::Eax,
                index: X86Register32::Edi,
                table: VirtualAddress::new(0x0040_1000),
            })
        );
    }

    #[test]
    fn byte_index_loads_need_an_absolute_table_and_a_scale_of_one() {
        assert_eq!(
            evidence(&[0x0f, 0xb6, 0x04, 0x0d, 0x00, 0x10, 0x40, 0x00]),
            Some(SwitchInstruction::ByteIndexLoad {
                destination: X86Register32::Eax,
                index: X86Register32::Ecx,
                table: VirtualAddress::new(0x0040_1000),
            })
        );
        assert_eq!(
            evidence(&[0x0f, 0xb6, 0x84, 0x08, 0x00, 0x10, 0x40, 0x00]),
            None
        );
        assert_eq!(
            evidence(&[0x0f, 0xb6, 0x04, 0x4d, 0x00, 0x10, 0x40, 0x00]),
            None
        );
        assert_eq!(
            evidence(&[0x66, 0x0f, 0xb6, 0x04, 0x0d, 0x00, 0x10, 0x40, 0x00]),
            None
        );
    }
}
