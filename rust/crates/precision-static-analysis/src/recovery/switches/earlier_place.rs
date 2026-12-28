use precision_decoder::{
    ControlFlow, MemoryPlace, RegisterPart, StackWrite, TypedInstruction, ValuePlace, ValueWidth,
    X86Register32,
};

/// The place of a whole register.
pub(super) const fn whole(register: X86Register32) -> ValuePlace {
    ValuePlace::Register(RegisterPart {
        register,
        width: ValueWidth::Double,
    })
}

/// Where the value that `place` holds after the instruction was before it.
///
/// Nothing is returned when the instruction computes the value or may change it.
pub(super) fn earlier_place(typed: &TypedInstruction, place: ValuePlace) -> Option<ValuePlace> {
    match place {
        ValuePlace::Register(part) => earlier_part(typed, part),
        ValuePlace::Memory(memory) => earlier_memory(typed, memory),
    }
}

fn earlier_part(typed: &TypedInstruction, part: RegisterPart) -> Option<ValuePlace> {
    if let Some(copy) = typed.register_copy()
        && copy.destination == part.register
    {
        return Some(ValuePlace::Register(RegisterPart {
            register: copy.source,
            ..part
        }));
    }
    if let Some(load) = typed.value_load()
        && load.destination == part.register
    {
        return Some(narrowed(load.source, part.width));
    }
    let called_code_may_write = is_call(typed)
        && matches!(
            part.register,
            X86Register32::Eax | X86Register32::Ecx | X86Register32::Edx
        );
    (!called_code_may_write && !typed.registers_written()?.contains(part.register))
        .then_some(ValuePlace::Register(part))
}

/// The value stays where no instruction writes memory and nothing moves the base of its address.
fn earlier_memory(typed: &TypedInstruction, memory: MemoryPlace) -> Option<ValuePlace> {
    let base_moves = memory.base.is_some_and(|base| {
        typed
            .registers_written()
            .is_none_or(|written| written.contains(base))
    });
    if base_moves || is_call(typed) {
        return None;
    }
    if !typed.writes_memory()? {
        return Some(ValuePlace::Memory(memory));
    }
    let write = typed
        .stack_write()
        .filter(|write| Some(write.base) == memory.base)?;
    if !overlaps(write, memory) {
        return Some(ValuePlace::Memory(memory));
    }
    let register = write
        .stored
        .filter(|_| write.displacement == memory.displacement)?;
    Some(ValuePlace::Register(RegisterPart {
        register,
        width: memory.width,
    }))
}

fn overlaps(write: StackWrite, memory: MemoryPlace) -> bool {
    let (written, read) = (
        i64::from(write.displacement),
        i64::from(memory.displacement),
    );
    written < read + i64::from(memory.width.bytes()) && read < written + i64::from(write.bytes)
}

/// The low `width` bytes of a value that is extended with zeros.
fn narrowed(place: ValuePlace, width: ValueWidth) -> ValuePlace {
    match place {
        ValuePlace::Register(part) => ValuePlace::Register(RegisterPart {
            width: part.width.min(width),
            ..part
        }),
        ValuePlace::Memory(memory) => ValuePlace::Memory(MemoryPlace {
            width: memory.width.min(width),
            ..memory
        }),
    }
}

const fn is_call(typed: &TypedInstruction) -> bool {
    matches!(
        typed.control_flow(),
        Some(ControlFlow::DirectCall(_) | ControlFlow::IndirectCall(_))
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "synthetic instruction fixtures")]
mod tests {
    use precision_binary_model::VirtualAddress;
    use precision_decoder::{
        Decoder, MemoryPlace, RegisterPart, ValuePlace, ValueWidth,
        X86Register32::{self, Eax, Ebp, Ecx, Edx},
    };
    use precision_decoder_iced_x86::IcedDecoder;

    use super::{earlier_place, whole};

    const fn part(register: X86Register32, width: ValueWidth) -> ValuePlace {
        ValuePlace::Register(RegisterPart { register, width })
    }

    const fn memory(base: X86Register32, displacement: i32, width: ValueWidth) -> ValuePlace {
        ValuePlace::Memory(MemoryPlace {
            base: Some(base),
            displacement,
            width,
        })
    }

    #[test]
    fn a_value_is_followed_to_the_place_it_was_read_from() {
        let (byte, word, double) = (ValueWidth::Byte, ValueWidth::Word, ValueWidth::Double);
        let slot = memory(Ebp, -8, double);
        for (code, place, expected, reason) in [
            (&[0x8b, 0xc1][..], whole(Eax), Some(whole(Ecx)), "a copy"),
            (
                &[0x0f, 0xb6, 0xd0],
                whole(Edx),
                Some(part(Eax, byte)),
                "a byte",
            ),
            (
                &[0x0f, 0xb7, 0xd0],
                part(Edx, byte),
                Some(part(Eax, byte)),
                "the byte of two",
            ),
            (&[0x8b, 0x45, 0xf8], whole(Eax), Some(slot), "a load"),
            (
                &[0x8b, 0x45, 0xf8],
                part(Eax, word),
                Some(memory(Ebp, -8, word)),
                "a part of a load",
            ),
            (&[0x89, 0x45, 0xf8], slot, Some(whole(Eax)), "its store"),
            (&[0x89, 0x45, 0xf4], slot, Some(slot), "a store beside it"),
            (&[0x89, 0x45, 0xf6], slot, None, "a store over a part"),
            (&[0x89, 0x01], slot, None, "a store anywhere"),
            (&[0x8b, 0x01], slot, Some(slot), "a load of another value"),
            (&[0x5d], slot, None, "another base"),
            (&[0xe8, 0, 0, 0, 0], slot, None, "a call"),
            (&[0x40], whole(Eax), None, "an increment"),
            (&[0x41], whole(Eax), Some(whole(Eax)), "another register"),
        ] {
            let instruction = IcedDecoder
                .decode_typed(code, VirtualAddress::new(0x0040_1000))
                .unwrap();
            assert_eq!(earlier_place(&instruction, place), expected, "{reason}");
        }
    }
}
