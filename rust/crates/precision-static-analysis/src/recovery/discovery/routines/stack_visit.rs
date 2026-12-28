use std::collections::BTreeMap;

use precision_binary_model::VirtualAddress;
use precision_decoder::{
    ControlFlow, CpuFlags, RegisterImmediate, StackChange, StackWrite, TypedInstruction,
    X86Register32, X86RegisterSet,
};

use super::stack_frame::StackFrame;

/// Facts retained by a single walk to distinguish a counted loop from a possible repetition.
#[derive(Debug, Clone, Copy)]
pub(super) struct StackVisit {
    pub(super) end: VirtualAddress,
    incoming: StackFrame,
    write: Option<StackWrite>,
    immediate: Option<RegisterImmediate>,
    decrement: Option<X86Register32>,
    written: Option<X86RegisterSet>,
    writes_zero: bool,
    falls_through: bool,
    additive: bool,
}

impl StackVisit {
    pub(super) fn new(
        end: VirtualAddress,
        incoming: StackFrame,
        instruction: &TypedInstruction,
    ) -> Self {
        let written = instruction.registers_written();
        let additive = match instruction.stack_change() {
            Some(StackChange::Takes(_)) => true,
            Some(StackChange::FrameAddress(_) | StackChange::ClosesFrame) => false,
            None => written.is_some_and(|set| !set.contains(X86Register32::Esp)),
        };
        Self {
            end,
            incoming,
            write: instruction.stack_write(),
            immediate: instruction.register_immediate(),
            decrement: instruction.decremented_register(),
            written,
            writes_zero: instruction
                .flags_written()
                .is_none_or(|flags| flags.intersects(CpuFlags::ZERO)),
            falls_through: instruction.control_flow() == Some(ControlFlow::Next),
            additive,
        }
    }

    /// The walk has already visited the body once. A proven count lets the exit
    /// retain its exact depth without decoding or executing the body again.
    pub(super) fn on_fallthrough(
        visited: &BTreeMap<VirtualAddress, Self>,
        target: VirtualAddress,
        next: VirtualAddress,
        branch: &TypedInstruction,
        frame: StackFrame,
    ) -> Option<StackFrame> {
        let Some(header) = visited.get(&target).filter(|_| target < next) else {
            return Some(frame);
        };
        let Some((shift, stride)) = Self::remaining_shift(visited, target, next, branch, frame)
        else {
            return Some(frame.after_unknown_repetitions(header.incoming));
        };
        // Depth extrema are at the endpoints. A memory write can cross the
        // return address on an intermediate visit even when the extrema fit.
        for visit in visited.range(target..next).map(|(_, visit)| visit) {
            let last = visit.incoming.after_repetitions(shift)?;
            if visit.write.is_some_and(|write| {
                visit
                    .incoming
                    .overwrites_return_on_any_visit(write, last, stride)
            }) {
                return None;
            }
        }
        frame.after_repetitions(shift)
    }

    /// Follow the last writer of ZF to a single full-width decrement, then the
    /// counter to a literal assignment outside the body on the same straight path.
    fn remaining_shift(
        visited: &BTreeMap<VirtualAddress, Self>,
        target: VirtualAddress,
        next: VirtualAddress,
        branch: &TypedInstruction,
        frame: StackFrame,
    ) -> Option<(i128, u32)> {
        if branch.branches_if_not_zero() != Some(true) {
            return None;
        }
        let (decrement, writer) = visited
            .range(target..next)
            .rev()
            .find(|(_, step)| step.writes_zero)?;
        let register = writer.decrement?;
        let mut path = visited.range(..next).rev();
        let (&branch_address, jump) = path.next()?;
        if jump.end != next {
            return None;
        }
        let mut successor = branch_address;
        for (&address, step) in path {
            if step.end != successor || !step.falls_through {
                return None;
            }
            successor = address;
            let written = step.written?;
            if address < target {
                if written.contains(register) {
                    let literal = step.immediate.filter(|value| value.register == register)?;
                    let first = visited.get(&target)?.incoming.exact_depth()?;
                    let last = frame.exact_depth()?;
                    let difference = i128::from(last) - i128::from(first);
                    let remaining = literal.value.wrapping_sub(1);
                    return Some((difference * i128::from(remaining), first.abs_diff(last)));
                }
            } else if !step.additive
                || written.contains(X86Register32::Ebp)
                || (address != *decrement && written.contains(register))
                || step.incoming.exact_depth().is_none()
            {
                return None;
            }
        }
        None
    }
}
