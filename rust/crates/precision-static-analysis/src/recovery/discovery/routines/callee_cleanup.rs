use std::collections::BTreeMap;

use precision_binary_model::VirtualAddress;
use precision_decoder::{ControlFlow, DecodedInstruction};
use precision_pass_host::{PassBudget, PassStop};

use super::super::super::graph::instruction_graph::end;
use super::constants::MAX_HELPER_INSTRUCTIONS;
use super::stack_frame::StackFrame;

/// A decoded leaf with a single path proves the number of argument bytes it releases.
/// Never guess from a nearby return, a partial body or one arm of a branch.
pub(super) fn callee_cleanup(
    target: Option<VirtualAddress>,
    instructions: &BTreeMap<VirtualAddress, DecodedInstruction>,
    budget: &PassBudget<'_>,
) -> Result<Option<u16>, PassStop> {
    let Some(mut address) = target else {
        return Ok(None);
    };
    let mut frame = StackFrame::ENTRY;
    for (&start, instruction) in instructions.range(address..).take(MAX_HELPER_INSTRUCTIONS) {
        budget.checkpoint()?;
        if start != address {
            break;
        }
        let typed = instruction.typed();
        if typed.control_flow() == Some(ControlFlow::Return) {
            return Ok(typed
                .return_cleanup()
                .filter(|_| frame.exact_depth() == Some(0)));
        }
        if typed.control_flow() != Some(ControlFlow::Next) || frame.overwrites_return_address(typed)
        {
            break;
        }
        let Some(next) = typed
            .registers_written()
            .and_then(|written| frame.after(typed, written))
        else {
            break;
        };
        if next.depth_is_unknown() {
            break;
        }
        frame = next;
        address = end(start, instruction);
    }
    Ok(None)
}
