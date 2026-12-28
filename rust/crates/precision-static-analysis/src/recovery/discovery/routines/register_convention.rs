use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use precision_binary_model::VirtualAddress;
use precision_decoder::{ControlFlow, DecodedInstruction, X86Register32, X86RegisterSet};
use precision_pass_host::{PassBudget, PassStop};

use super::super::super::{graph::instruction_graph::end, seeds::Seeds};
use super::callee_cleanup::callee_cleanup;
use super::constants::{FEWEST_WITNESSES, MAX_CHECKED_INSTRUCTIONS, WITNESSES_ON_A_SIDE};
use super::stack_frame::StackFrame;
use super::stack_visit::StackVisit;
use crate::SeedOrigin;

/// Registers that a called function can owe to its caller.
pub(super) const KEPT_REGISTERS: [X86Register32; 4] = [
    X86Register32::Ebx,
    X86Register32::Esi,
    X86Register32::Edi,
    X86Register32::Ebp,
];

/// Which registers the functions of a program hand back to their callers, as its own code shows.
///
/// The compiler of a program decides, and one image can hold the code of several compilers.
/// Each function that a direct call reaches is a witness for the registers it writes.
/// It keeps one when it saves the value of its caller first.
#[derive(Debug, Default)]
pub(in crate::recovery) struct RegisterConvention {
    read: BTreeSet<VirtualAddress>,
    /// For each of the registers, whether each witness keeps it.
    witnesses: [BTreeMap<VirtualAddress, bool>; KEPT_REGISTERS.len()],
}

impl RegisterConvention {
    /// Reads the functions that direct calls reach and that no earlier call of this method has read.
    pub(in crate::recovery) fn learn(
        &mut self,
        instructions: &BTreeMap<VirtualAddress, DecodedInstruction>,
        seeds: &Seeds,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), PassStop> {
        for (&entry, evidence) in seeds {
            budget.checkpoint()?;
            let is_called = evidence
                .iter()
                .any(|evidence| evidence.origin == SeedOrigin::DirectCall);
            if !is_called || self.read.contains(&entry) {
                continue;
            }
            budget.charge_storage::<VirtualAddress>(0)?;
            self.read.insert(entry);
            let (saved, lost) = uses_of(entry, instructions, seeds, budget)?;
            for (register, witnesses) in KEPT_REGISTERS.into_iter().zip(&mut self.witnesses) {
                if saved.contains(register) || lost.contains(register) {
                    budget.charge_storage::<(VirtualAddress, bool)>(0)?;
                    witnesses.insert(entry, saved.contains(register));
                }
            }
        }
        Ok(())
    }

    /// The registers that a function at `address` hands back, by the witnesses on both sides of it.
    ///
    /// A register that most of them lose is none.
    /// Too few witnesses show nothing, and the register then counts as kept.
    pub(super) fn kept_around(&self, address: VirtualAddress) -> X86RegisterSet {
        KEPT_REGISTERS
            .into_iter()
            .zip(&self.witnesses)
            .filter(|(_, witnesses)| {
                let before = witnesses.range(..address).rev().take(WITNESSES_ON_A_SIDE);
                let after = witnesses.range(address..).take(WITNESSES_ON_A_SIDE);
                let (all, keeping) = before.chain(after).fold((0, 0), |(all, keeping), entry| {
                    (all + 1, keeping + usize::from(*entry.1))
                });
                all < FEWEST_WITNESSES || keeping >= all - keeping
            })
            .fold(X86RegisterSet::NONE, |kept, (register, _)| {
                kept.with(register)
            })
    }
}

/// The registers that the function at `entry` saves, and those it writes while they hold the value of its caller.
fn uses_of(
    entry: VirtualAddress,
    instructions: &BTreeMap<VirtualAddress, DecodedInstruction>,
    seeds: &Seeds,
    budget: &PassBudget<'_>,
) -> Result<(X86RegisterSet, X86RegisterSet), PassStop> {
    let (mut saved, mut lost) = (X86RegisterSet::NONE, X86RegisterSet::NONE);
    let mut pending = vec![(entry, X86RegisterSet::NONE, StackFrame::ENTRY)];
    let mut visited = BTreeMap::new();
    while let Some((address, mut touched, stack)) = pending.pop()
        && visited.len() < MAX_CHECKED_INSTRUCTIONS
    {
        budget.checkpoint()?;
        let Some(instruction) = instructions.get(&address) else {
            continue;
        };
        if address != entry && seeds.contains_key(&address) {
            continue;
        }
        let Entry::Vacant(first) = visited.entry(address) else {
            continue;
        };
        let typed = instruction.typed();
        let next = end(address, instruction);
        first.insert(StackVisit::new(next, stack, typed));
        let stored = stack.saved_register(typed);
        for register in KEPT_REGISTERS {
            if touched.contains(register) || typed.no_operation() == Some(true) {
                continue;
            }
            if stored == Some(register) || typed.pushes_every_register() == Some(true) {
                saved = saved.with(register);
                touched = touched.with(register);
            } else if typed
                .registers_written()
                .is_some_and(|written| written.contains(register))
            {
                lost = lost.with(register);
                touched = touched.with(register);
            }
        }
        let frame = typed
            .registers_written()
            .and_then(|written| stack.after(typed, written))
            .unwrap_or(StackFrame::UNKNOWN);
        match typed.control_flow() {
            Some(ControlFlow::ConditionalBranch(target)) => {
                pending.push((target, touched, frame));
                if let Some(exit) = StackVisit::on_fallthrough(&visited, target, next, typed, frame)
                {
                    pending.push((next, touched, exit));
                }
            }
            Some(ControlFlow::DirectJump(target)) => pending.push((target, touched, frame)),
            Some(ControlFlow::Next) => pending.push((next, touched, frame)),
            Some(flow @ (ControlFlow::DirectCall(_) | ControlFlow::IndirectCall(_))) => {
                let cleanup = callee_cleanup(flow.direct_target(), instructions, budget)?;
                if let Some(after) = frame.after_call(cleanup) {
                    pending.push((next, touched, after));
                }
            }
            Some(
                ControlFlow::Return
                | ControlFlow::IndirectJump(_)
                | ControlFlow::Interrupt
                | ControlFlow::Exception
                | ControlFlow::FarTransfer,
            )
            | None => {}
        }
    }
    Ok((saved, lost))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use precision_binary_model::VirtualAddress;

    use super::{KEPT_REGISTERS, RegisterConvention, X86Register32};

    /// The convention of a program whose functions, 16 bytes apart from zero on, keep ebx or not as `keeps` says.
    fn convention(keeps: impl IntoIterator<Item = bool>) -> RegisterConvention {
        let mut convention = RegisterConvention::default();
        let witnesses: BTreeMap<_, _> = (0..)
            .step_by(16)
            .map(VirtualAddress::new)
            .zip(keeps)
            .collect();
        for (register, place) in KEPT_REGISTERS.into_iter().zip(&mut convention.witnesses) {
            if register == X86Register32::Ebx {
                place.clone_from(&witnesses);
            }
        }
        convention
    }

    #[test]
    fn the_functions_around_an_address_tell_whether_a_register_is_kept() {
        for (keeps, address, expected, reason) in [
            (vec![], 0, true, "nothing is known"),
            (vec![false; 15], 0, true, "too few witnesses"),
            (vec![false; 16], 0, false, "all lose it"),
            (vec![true; 64], 512, true, "all keep it"),
            (
                [vec![true; 48], vec![false; 48]].concat(),
                256,
                true,
                "among the functions of the compiler that keeps it",
            ),
            (
                [vec![true; 48], vec![false; 48]].concat(),
                1280,
                false,
                "among the functions of the other compiler",
            ),
            (
                [vec![true; 40], vec![false; 8], vec![true; 40]].concat(),
                44 * 16,
                true,
                "beside a few hand-written routines",
            ),
        ] {
            let kept = convention(keeps).kept_around(VirtualAddress::new(address));
            assert_eq!(kept.contains(X86Register32::Ebx), expected, "{reason}");
            assert!(kept.contains(X86Register32::Esi), "{reason}");
        }
    }
}
