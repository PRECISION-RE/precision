use precision_decoder::{StackChange, StackWrite, TypedInstruction, X86Register32, X86RegisterSet};

use super::constants::SAVED_REGISTER_BYTES;

/// Bounds of the taken bytes: the code of a call can release the arguments it was given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Depth {
    least: u32,
    /// Absent when nothing bounds the depth.
    most: Option<u32>,
}

impl Depth {
    const UNKNOWN: Self = Self {
        least: 0,
        most: None,
    };

    const fn exactly(bytes: u32) -> Self {
        Self {
            least: bytes,
            most: Some(bytes),
        }
    }

    fn exact(self) -> Option<u32> {
        self.most.filter(|most| *most == self.least)
    }

    /// The depth after `taken` more bytes, or nothing when more is released than was taken.
    fn after(self, taken: i32) -> Option<Self> {
        let most = match self.most {
            Some(most) => Some(most.checked_add_signed(taken)?),
            None => None,
        };
        Some(Self {
            least: self.least.saturating_add_signed(taken),
            most,
        })
    }
}

/// The part of the stack that a path has taken since entering its function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct StackFrame {
    depth: Depth,
    /// Depth of the address in EBP when its relation to the entry stack is known.
    frame: Option<u32>,
}

impl StackFrame {
    pub(super) const ENTRY: Self = Self {
        depth: Depth::exactly(0),
        frame: None,
    };
    pub(super) const UNKNOWN: Self = Self {
        depth: Depth::UNKNOWN,
        frame: None,
    };

    /// A known return can release only bytes held by the caller. An unresolved
    /// call may consume any of them, including none.
    pub(super) fn after_call(self, cleanup: Option<u16>) -> Option<Self> {
        let depth = match cleanup {
            Some(bytes) => self.depth.after(-i32::from(bytes))?,
            None => Depth {
                least: 0,
                most: self.depth.most,
            },
        };
        Some(Self { depth, ..self })
    }

    pub(super) fn after(
        self,
        instruction: &TypedInstruction,
        written: X86RegisterSet,
    ) -> Option<Self> {
        let depth = self.depth_after(instruction, written)?;
        Some(Self {
            depth,
            frame: self.frame_after(instruction, written, depth),
        })
    }

    /// With no known iteration count a change in depth can repeat in the same direction.
    pub(super) fn after_unknown_repetitions(self, header: Self) -> Self {
        let mut depth = self.depth;
        if depth.least < header.depth.least {
            depth.least = 0;
        }
        if let (Some(first), Some(last)) = (header.depth.most, depth.most)
            && last > first
        {
            depth.most = None;
        }
        Self {
            depth,
            frame: self.frame.filter(|_| self.frame == header.frame),
        }
    }

    /// Apply the remaining iterations to each exact depth of the first one.
    /// The stack must fit on every instruction, including temporary pops before a push.
    pub(super) fn after_repetitions(self, shift: i128) -> Option<Self> {
        let bytes = u32::try_from(i128::from(self.exact_depth()?) + shift).ok()?;
        Some(Self {
            depth: Depth::exactly(bytes),
            ..self
        })
    }

    pub(super) const fn can_return(self) -> bool {
        self.depth.least == 0
    }

    pub(super) const fn depth_is_unknown(self) -> bool {
        self.depth.most.is_none()
    }

    pub(super) fn exact_depth(self) -> Option<u32> {
        self.depth.exact()
    }

    pub(super) fn base_depth(self, base: X86Register32) -> Option<u32> {
        match base {
            X86Register32::Esp => self.exact_depth(),
            X86Register32::Ebp => self.frame,
            _ => None,
        }
    }

    /// The entire register must land between the current ESP and the return address.
    /// After a call the lower bound is all the space guaranteed on this path.
    pub(super) fn saved_register(self, instruction: &TypedInstruction) -> Option<X86Register32> {
        if let Some(register) = instruction.pushed_register() {
            return Some(register);
        }
        let write = instruction.stack_write()?;
        let register = write.stored?;
        let bytes = SAVED_REGISTER_BYTES.cast_unsigned();
        if write.bytes != bytes {
            return None;
        }
        let base = match write.base {
            X86Register32::Esp => self.depth.least,
            X86Register32::Ebp => self.frame?,
            _ => return None,
        };
        let depth = i64::from(base) - i64::from(write.displacement);
        (i64::from(bytes)..=i64::from(self.depth.least))
            .contains(&depth)
            .then_some(register)
    }

    pub(super) fn overwrites_return_address(self, instruction: &TypedInstruction) -> bool {
        instruction
            .stack_write()
            .is_some_and(|write| self.overwrites_return_on_any_visit(write, self, 0))
    }

    /// The return address starts at a depth in the arithmetic progression
    /// between the first and last visits. A write must overlap a depth the
    /// loop actually reaches, even if neither endpoint is touched.
    pub(super) fn overwrites_return_on_any_visit(
        self,
        write: StackWrite,
        last: Self,
        stride: u32,
    ) -> bool {
        let Some((first, last)) = self.base_depth(write.base).zip(last.base_depth(write.base))
        else {
            return false;
        };
        let lowest = i64::from(first.min(last));
        let highest = i64::from(first.max(last));
        let start = i64::from(write.displacement);
        let end = start + i64::from(write.bytes.max(1));
        // A return slot starting just before the write can overlap its first byte.
        let lower = lowest.max(start - i64::from(SAVED_REGISTER_BYTES) + 1);
        let upper = highest.min(end - 1);
        lower <= upper
            && (stride == 0 || (lowest - lower).rem_euclid(i64::from(stride)) <= upper - lower)
    }

    fn depth_after(self, instruction: &TypedInstruction, written: X86RegisterSet) -> Option<Depth> {
        match (instruction.stack_change(), self.frame) {
            (Some(StackChange::Takes(taken)), _) => self.depth.after(taken),
            (Some(StackChange::FrameAddress(displacement)), Some(frame)) => {
                Depth::exactly(frame).after(displacement.wrapping_neg())
            }
            (Some(StackChange::ClosesFrame), Some(frame)) => {
                Depth::exactly(frame).after(-SAVED_REGISTER_BYTES)
            }
            (Some(StackChange::FrameAddress(_) | StackChange::ClosesFrame), None) => {
                Some(Depth::UNKNOWN)
            }
            (None, _) if instruction.control_flow().is_some_and(leaves_sequence) => {
                Some(self.depth)
            }
            (None, _) if written.contains(X86Register32::Esp) => Some(Depth::UNKNOWN),
            (None, _) => Some(self.depth),
        }
    }

    fn frame_after(
        self,
        instruction: &TypedInstruction,
        written: X86RegisterSet,
        depth: Depth,
    ) -> Option<u32> {
        if !written.contains(X86Register32::Ebp) {
            return self.frame;
        }
        let displacement = match (instruction.register_copy(), instruction.register_address()) {
            (Some(copy), _) if copy.source == X86Register32::Esp => 0,
            (_, Some(address)) if address.base == X86Register32::Esp => address.displacement,
            _ => return None,
        };
        depth
            .exact()?
            .checked_add_signed(displacement.checked_neg()?)
    }
}

/// Whether the called code or the caller decides what the instruction does to the stack.
const fn leaves_sequence(flow: precision_decoder::ControlFlow) -> bool {
    use precision_decoder::ControlFlow;
    matches!(
        flow,
        ControlFlow::DirectCall(_) | ControlFlow::IndirectCall(_) | ControlFlow::Return
    )
}
