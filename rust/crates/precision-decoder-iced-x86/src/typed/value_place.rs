use iced_x86::{Instruction, MemorySize, Mnemonic, OpKind, Register};
use precision_decoder::{MemoryPlace, RegisterPart, ValueLoad, ValuePlace, ValueWidth};

pub(super) fn value_load_of(instruction: &Instruction) -> Option<ValueLoad> {
    if instruction.op0_kind() != OpKind::Register {
        return None;
    }
    let destination = super::register32(instruction.op0_register())?;
    let source = match (instruction.mnemonic(), instruction.op1_kind()) {
        (Mnemonic::Movzx, OpKind::Register) => {
            ValuePlace::Register(register_part(instruction.op1_register())?)
        }
        (Mnemonic::Mov | Mnemonic::Movzx, OpKind::Memory) => {
            ValuePlace::Memory(memory_place(instruction)?)
        }
        _ => return None,
    };
    Some(ValueLoad {
        destination,
        source,
    })
}

/// The low bytes that `register` names; the second byte of a register is none.
pub(crate) fn register_part(register: Register) -> Option<RegisterPart> {
    let width = match register {
        Register::AL | Register::BL | Register::CL | Register::DL => ValueWidth::Byte,
        _ if register.is_gpr16() => ValueWidth::Word,
        _ if register.is_gpr32() => ValueWidth::Double,
        _ => return None,
    };
    Some(RegisterPart {
        register: super::register32(register.full_register32())?,
        width,
    })
}

/// The memory operand as bytes at a fixed distance from one register or at a fixed address.
pub(crate) fn memory_place(instruction: &Instruction) -> Option<MemoryPlace> {
    if instruction.memory_index() != Register::None
        || instruction.segment_prefix() != Register::None
    {
        return None;
    }
    let base = match instruction.memory_base() {
        Register::None => None,
        base => Some(super::register32(base)?),
    };
    let width = match instruction.memory_size() {
        MemorySize::UInt8 | MemorySize::Int8 => ValueWidth::Byte,
        MemorySize::UInt16 | MemorySize::Int16 => ValueWidth::Word,
        MemorySize::UInt32 | MemorySize::Int32 => ValueWidth::Double,
        _ => return None,
    };
    Some(MemoryPlace {
        base,
        displacement: instruction.memory_displacement32().cast_signed(),
        width,
    })
}

#[cfg(test)]
mod tests {
    use iced_x86::{Decoder, DecoderOptions};
    use precision_decoder::{
        MemoryPlace, RegisterPart, ValuePlace, ValueWidth,
        X86Register32::{self, Eax, Ebp, Ecx, Edx},
    };

    use super::value_load_of;

    #[test]
    fn a_load_names_its_bytes_and_extends_them_with_zeros() {
        let register =
            |register, width| Some(ValuePlace::Register(RegisterPart { register, width }));
        let memory = |base, displacement, width| {
            Some(ValuePlace::Memory(MemoryPlace {
                base,
                displacement,
                width,
            }))
        };
        for (bytes, destination, source) in [
            // movzx edx, dl; movzx edx, ax
            (
                &[0x0f, 0xb6, 0xd2][..],
                Edx,
                register(Edx, ValueWidth::Byte),
            ),
            (&[0x0f, 0xb7, 0xd0], Edx, register(Eax, ValueWidth::Word)),
            // mov eax, [ebp - 0x38]; mov eax, [ecx]; mov eax, [0x402000]
            (
                &[0x8b, 0x45, 0xc8],
                Eax,
                memory(Some(Ebp), -0x38, ValueWidth::Double),
            ),
            (&[0x8b, 0x01], Eax, memory(Some(Ecx), 0, ValueWidth::Double)),
            (
                &[0xa1, 0, 0x20, 0x40, 0],
                Eax,
                memory(None, 0x0040_2000, ValueWidth::Double),
            ),
            // movzx ecx, byte [edx + 8]; movzx ecx, word [edx + 8]
            (
                &[0x0f, 0xb6, 0x4a, 8],
                Ecx,
                memory(Some(Edx), 8, ValueWidth::Byte),
            ),
            (
                &[0x0f, 0xb7, 0x4a, 8],
                Ecx,
                memory(Some(Edx), 8, ValueWidth::Word),
            ),
            // movzx edx, ah; movsx edx, dl; mov eax, [ecx + eax]; mov eax, fs:[0]; mov eax, ecx
            (&[0x0f, 0xb6, 0xd4], Edx, None),
            (&[0x0f, 0xbe, 0xd2], Edx, None),
            (&[0x8b, 0x04, 0x01], Eax, None),
            (&[0x64, 0xa1, 0, 0, 0, 0], Eax, None),
            (&[0x8b, 0xc1], Eax, None),
        ] {
            let instruction = Decoder::new(32, bytes, DecoderOptions::NONE).decode();
            let found = value_load_of(&instruction);
            assert_eq!(found.map(|load| load.source), source, "{bytes:02x?}");
            let named: Option<X86Register32> = found.map(|load| load.destination);
            assert_eq!(named, source.map(|_| destination), "{bytes:02x?}");
        }
    }
}
