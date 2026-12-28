use precision_binary_model::VirtualAddress;
use precision_decoder::ControlFlow;
use precision_pass_host::{PassBudget, PassStop};

use super::super::seeds::{self, Seeds};
use super::{
    recovered_code::RecoveredCode,
    routines::{FUNCTION_ALIGNMENT, RoutineMemory},
};
use crate::SeedOrigin;

/// Entries that functions reach by a jump in place of a call and a return.
///
/// The destination is aligned as functions are, a function can start there and a routine stands there.
/// It is also outside the function of the jump.
/// Either linker filler precedes it, or a known entry lies between it and the jump.
/// A block that several functions share is not aligned, so it stays in each of them.
pub(in crate::recovery) fn collect(
    code: &RecoveredCode<'_>,
    memory: &mut RoutineMemory,
    budget: &mut PassBudget<'_>,
) -> Result<Seeds, PassStop> {
    let (boundary, routine) = (code.boundary(), code.routine());
    let mut discovered = Seeds::new();
    for (&source, instruction) in code.instructions {
        budget.checkpoint()?;
        let Some(ControlFlow::DirectJump(target)) = instruction.control_flow() else {
            continue;
        };
        if code.seeds.contains_key(&target)
            || !target.get().is_multiple_of(FUNCTION_ALIGNMENT)
            || !boundary.opens(target)
            || !(boundary.follows_linker_filler(target) || is_apart(code.seeds, source, target))
        {
            continue;
        }
        if discovered.contains_key(&target) || routine.read_once(target, memory, budget)?.is_some()
        {
            seeds::insert(
                &mut discovered,
                target,
                SeedOrigin::JumpTarget,
                Some(source),
                budget,
            )?;
        }
    }
    Ok(discovered)
}

/// Whether a known entry separates the two addresses.
fn is_apart(seeds: &Seeds, source: VirtualAddress, target: VirtualAddress) -> bool {
    let (first, last) = (source.min(target), source.max(target));
    seeds.range(first..=last).any(|(entry, _)| *entry != first)
}
