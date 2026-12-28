use precision_decoder::{
    AccumulatorParts, TypedInstruction, ValuePlace, X86Register32, X86RegisterSet,
};

use super::{
    constants::SAVED_REGISTER_BYTES, register_convention::KEPT_REGISTERS, stack_frame::StackFrame,
};

/// What the code from an address on has done with the stack and the registers of its caller.
///
/// A function starts with the return address on top of the stack and with values it must hand back.
/// It uses these registers only to save them, until they are saved or the stack gives them back.
/// It never releases, returns over or overwrites a part of the stack that it did not take.
/// The inner blocks of a function break this early: they use what the start of the function prepared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct CallerState {
    /// Bytes of the stack taken since the entry.
    stack: StackFrame,
    /// Registers that still hold the value of the caller, saved nowhere.
    untouched: X86RegisterSet,
    /// Bytes of EAX whose value the code has assigned since entry.
    assigned: AccumulatorParts,
    /// End of the furthest load above the return address, relative to the first argument.
    argument_end: Option<u32>,
}

impl CallerState {
    /// The state on the first instruction of a function that owes the `kept` registers to its caller.
    pub(super) const fn at_entry(kept: X86RegisterSet) -> Self {
        Self {
            stack: StackFrame::ENTRY,
            untouched: kept,
            assigned: AccumulatorParts::NONE,
            argument_end: None,
        }
    }

    /// The state after a call of code that leaves another stack or frame than it found.
    pub(super) const fn after_frame_helper() -> Self {
        Self {
            stack: StackFrame::UNKNOWN,
            untouched: X86RegisterSet::NONE,
            assigned: AccumulatorParts::EAX,
            argument_end: None,
        }
    }

    /// The state after an ordinary call, which can release its arguments.
    pub(super) fn after_call(self, cleanup: Option<u16>) -> Option<Self> {
        Some(Self {
            stack: self.stack.after_call(cleanup)?,
            assigned: AccumulatorParts::EAX,
            ..self
        })
    }

    pub(super) const fn stack(self) -> StackFrame {
        self.stack
    }

    pub(super) const fn with_stack(self, stack: StackFrame) -> Self {
        Self { stack, ..self }
    }

    /// Whether a return here finds the return address of the caller.
    pub(super) const fn can_return(self) -> bool {
        self.stack.can_return()
    }

    /// A return that releases the argument bytes read along this path.
    pub(super) fn releases_read_argument(self, instruction: &TypedInstruction) -> bool {
        self.stack.exact_depth() == Some(0)
            && self
                .argument_end
                .zip(instruction.return_cleanup())
                .is_some_and(|(end, released)| end <= u32::from(released))
    }

    /// End of a fixed load wholly above the return address, measured from the first argument.
    fn read_argument_end(self, instruction: &TypedInstruction) -> Option<u32> {
        let ValuePlace::Memory(place) = instruction.value_load()?.source else {
            return None;
        };
        let depth = self.stack.base_depth(place.base?)?;
        u32::try_from(place.displacement)
            .ok()?
            .checked_sub(depth)?
            .checked_sub(SAVED_REGISTER_BYTES.cast_unsigned())?
            .checked_add(place.width.bytes())
    }

    /// Whether nothing bounds the stack taken since the entry.
    pub(super) const fn depth_is_unknown(self) -> bool {
        self.stack.depth_is_unknown()
    }

    /// Whether the code has taken a part of the stack since its entry.
    pub(super) fn holds_stack(self) -> bool {
        self.stack.exact_depth() != Some(0)
    }

    /// Whether `instruction` uses the value the caller left in the accumulator.
    ///
    /// Pushing the register is no use: compilers do it to take four bytes of the stack.
    pub(super) fn takes_accumulator(self, instruction: &TypedInstruction) -> bool {
        let read = instruction
            .accumulator_read()
            .unwrap_or(AccumulatorParts::EAX);
        !self.assigned.covers(read)
            && instruction.pushed_register() != Some(X86Register32::Eax)
            && instruction.pushes_every_register() != Some(true)
            && instruction.no_operation() != Some(true)
            && instruction
                .registers_read()
                .is_some_and(|read| read.contains(X86Register32::Eax))
    }

    /// The state after `instruction`, or nothing when it uses the caller as no function does.
    ///
    /// Calls and returns read their registers here; their effect on the stack is stated apart.
    pub(super) fn after(self, instruction: &TypedInstruction) -> Option<Self> {
        let (Some(read), Some(written)) = (
            instruction.registers_read(),
            instruction.registers_written(),
        ) else {
            return Some(Self::after_frame_helper());
        };
        if self.stack.overwrites_return_address(instruction) {
            return None;
        }
        let untouched = if instruction.pushes_every_register() == Some(true) {
            X86RegisterSet::NONE
        } else {
            match self.stack.saved_register(instruction) {
                Some(saved) => self.untouched.without(saved),
                None => self.untouched,
            }
        };
        let uses_caller = KEPT_REGISTERS.into_iter().any(|register| {
            untouched.contains(register) && (read.contains(register) || written.contains(register))
        });
        if uses_caller && instruction.no_operation() != Some(true) {
            return None;
        }
        Some(Self {
            stack: self.stack.after(instruction, written)?,
            untouched,
            argument_end: self.argument_end.max(self.read_argument_end(instruction)),
            assigned: if instruction
                .registers_written_in_full()
                .is_some_and(|whole| whole.contains(X86Register32::Eax))
            {
                AccumulatorParts::EAX
            } else {
                self.assigned
                    .union(instruction.accumulator_written().unwrap_or_default())
            },
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "synthetic instruction fixtures")]
mod tests {
    use precision_binary_model::VirtualAddress;
    use precision_decoder::{ControlFlow, Decoder};
    use precision_decoder_iced_x86::IcedDecoder;

    use super::{CallerState, KEPT_REGISTERS, X86RegisterSet};

    /// The state at the entry of a function that keeps every register it can owe.
    fn at_entry() -> CallerState {
        CallerState::at_entry(
            KEPT_REGISTERS
                .into_iter()
                .fold(X86RegisterSet::NONE, X86RegisterSet::with),
        )
    }

    /// The state after the instructions of `code`, or the offset of the one that misuses the caller.
    fn state_after(code: &[u8]) -> Result<CallerState, usize> {
        let mut state = at_entry();
        let mut offset = 0;
        while let Some(rest) = code.get(offset..).filter(|rest| !rest.is_empty()) {
            let address = VirtualAddress::new(0x0040_1000 + offset as u64);
            let instruction = IcedDecoder.decode_typed(rest, address).unwrap();
            state = state.after(&instruction).ok_or(offset)?;
            if matches!(
                instruction.control_flow(),
                Some(ControlFlow::DirectCall(_) | ControlFlow::IndirectCall(_))
            ) {
                state = state.after_call(None).ok_or(offset)?;
            }
            offset += usize::from(instruction.length().get());
        }
        Ok(state)
    }

    #[test]
    fn a_function_saves_what_it_uses_and_gives_back_what_it_takes() {
        for (code, reason) in [
            // push ebp; mov ebp, esp; sub esp, 8; push esi; mov esi, [ebp + 8]; mov [ebp - 4], esi; pop esi; leave
            (
                &[
                    0x55, 0x8b, 0xec, 0x83, 0xec, 8, 0x56, 0x8b, 0x75, 8, 0x89, 0x75, 0xfc, 0x5e,
                    0xc9,
                ][..],
                "frame register",
            ),
            // sub esp, 0x1c; mov [esp + 0x18], ebx; mov ebx, [esp + 0x20]; mov ebx, [esp + 0x18]; add esp, 0x1c
            (
                &[
                    0x83, 0xec, 0x1c, 0x89, 0x5c, 0x24, 0x18, 0x8b, 0x5c, 0x24, 0x20, 0x8b, 0x5c,
                    0x24, 0x18, 0x83, 0xc4, 0x1c,
                ],
                "register stored in the own stack",
            ),
            // mov eax, [esp + 4]; mov [esp + 4], ecx
            (
                &[0x8b, 0x44, 0x24, 4, 0x89, 0x4c, 0x24, 4],
                "argument of its own",
            ),
            // mov edi, edi; push ebp; mov ebp, esp; pop ebp
            (&[0x8b, 0xff, 0x55, 0x8b, 0xec, 0x5d], "room for a patch"),
            // push ecx; call; the callee released the argument
            (&[0x51, 0xe8, 0, 0, 0, 0], "callee releases"),
            // xor eax, eax
            (&[0x33, 0xc0], "leaf"),
            // pushad; pushfd; mov ebx, esi; popfd; popad
            (&[0x60, 0x9c, 0x8b, 0xde, 0x9d, 0x61], "every register"),
        ] {
            assert!(
                state_after(code).is_ok_and(CallerState::can_return),
                "{reason}"
            );
        }
    }

    #[test]
    fn a_frame_based_save_must_fit_the_space_still_held() {
        for prefix in [&[][..], &[0x36]] {
            // Reserve four bytes under EBP, save EBX in them and restore it.
            let enter = [0x55, 0x8b, 0xec, 0x51];
            for (offset, owned) in [(-8_i8, false), (-5, false), (-4, true), (8, false)] {
                let body = [
                    &enter[..],
                    prefix,
                    &[0x89, 0x5d, offset.cast_unsigned(), 0x33, 0xdb, 0x5b, 0xc9],
                ]
                .concat();
                if owned {
                    assert!(
                        state_after(&body).is_ok_and(CallerState::can_return),
                        "{body:02x?}"
                    );
                } else {
                    assert_eq!(state_after(&body), Err(enter.len()), "{body:02x?}");
                }
            }
            // A slot under EBP ceases to be ours after it is released.
            let released = [&enter[..], &[0x59], prefix, &[0x89, 0x5d, 0xfc]].concat();
            assert_eq!(
                state_after(&released),
                Err(enter.len() + 1),
                "{released:02x?}"
            );
        }
    }

    #[test]
    fn a_save_after_a_call_needs_space_the_callee_could_not_have_released() {
        // The call may release its argument. Only the next push is certain to remain.
        let entry = [0x51, 0xe8, 0, 0, 0, 0, 0x51];
        let ours = [&entry[..], &[0x89, 0x1c, 0x24, 0x33, 0xdb, 0x5b]].concat();
        assert!(state_after(&ours).is_ok_and(CallerState::can_return));
        let argument = [&entry[..], &[0x89, 0x5c, 0x24, 4]].concat();
        assert_eq!(state_after(&argument), Err(entry.len()));
    }

    #[test]
    fn a_write_can_cross_either_end_of_the_saved_return_address() {
        // The four bytes of a store at -4 end just before the return address. At 4 they start just after it.
        for displacement in [-4_i8, -3, -1, 0, 1, 3, 4] {
            let code = [0x89, 0x44, 0x24, displacement.cast_unsigned()];
            assert_eq!(
                state_after(&code).is_err(),
                (-3..=3).contains(&displacement),
                "{displacement}"
            );
        }
    }

    #[test]
    fn an_inner_block_uses_the_state_that_its_function_prepared() {
        for (code, offset, reason) in [
            (&[0x8b, 0x45, 8][..], 0, "reads ebp"),
            (&[0x8b, 0xc6], 0, "reads esi"),
            (&[0x33, 0xdb], 0, "writes ebx"),
            (&[0x51, 0x8b, 0xf0], 1, "writes esi"),
            (&[0x5e], 0, "pops the return address"),
            (&[0x83, 0xc4, 0x18], 0, "releases a stack it did not take"),
            (&[0x89, 0x04, 0x24], 0, "overwrites the return address"),
            (
                &[0xd9, 0x1c, 0x24],
                0,
                "stores a float over the return address",
            ),
            (
                &[0x55, 0x8b, 0xec, 0x89, 0x45, 4],
                3,
                "overwrites it through ebp",
            ),
            (&[0xc9], 0, "closes a frame it did not open"),
        ] {
            assert_eq!(state_after(code), Err(offset), "{reason}");
        }
    }

    #[test]
    fn a_value_in_the_accumulator_comes_from_the_caller_until_the_code_sets_one() {
        for (code, expected) in [
            (&[0x8b, 0x08][..], true),
            (&[0x50], false),
            (&[0x33, 0xc0, 0x8b, 0x08], false),
            // Reading AH after FNSTSW AX uses the local status word.
            (&[0xdf, 0xe0, 0x9e], false),
            // Assign AL alone, then AH as well, before reading AX.
            (&[0x8a, 0xc1, 0x66, 0x85, 0xc0], true),
            (&[0x8a, 0xc1, 0x8a, 0xe2, 0x66, 0x85, 0xc0], false),
            // A conditional move may preserve the original accumulator.
            (&[0x0f, 0x44, 0xc1, 0x8b, 0x08], true),
            // or eax, -1; pushad
            (&[0x83, 0xc8, 0xff], false),
            (&[0x60], false),
            (&[0xe8, 0, 0, 0, 0, 0x8b, 0x08], false),
        ] {
            let mut state = at_entry();
            let mut offset = 0;
            let mut takes = false;
            while let Some(rest) = code.get(offset..).filter(|rest| !rest.is_empty()) {
                let instruction = IcedDecoder
                    .decode_typed(rest, VirtualAddress::new(0x0040_1000 + offset as u64))
                    .unwrap();
                takes |= state.takes_accumulator(&instruction);
                state = state.after(&instruction).unwrap();
                if matches!(instruction.control_flow(), Some(ControlFlow::DirectCall(_))) {
                    state = state.after_call(None).unwrap();
                }
                offset += usize::from(instruction.length().get());
            }
            assert_eq!(takes, expected, "{code:02x?}");
        }
    }

    #[test]
    fn a_return_needs_the_whole_stack_back() {
        assert!(!state_after(&[0x56]).unwrap().can_return());
        assert!(!state_after(&[0x83, 0xec, 0x10, 0x59]).unwrap().can_return());
        // and esp, -8 leaves the depth unknown.
        let aligned = state_after(&[0x56, 0x83, 0xe4, 0xf8]).unwrap();
        assert!(aligned.can_return() && aligned.depth_is_unknown());
    }
}
