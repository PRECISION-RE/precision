use precision_binary_model::VirtualAddress;
use precision_decoder::{ControlFlow, DecodedInstruction};
use precision_loader::Section;
use precision_pass_host::{PassBudget, PassStop};

use super::super::{
    graph::instruction_graph::end,
    seeds::{self, Seeds},
};
use super::{
    recovered_code::RecoveredCode,
    routines::{self, Routine, RoutineFact, RoutineMemory},
};
use crate::SeedOrigin;

/// Entries of the routines that lie between the recovered ones and that nothing recovered leads to.
///
/// The routine stands on its own and never enters recovered code past an entry.
/// Without linker filler, a branch to the entry or into its path to a switch identifies an inner block.
/// Only filler lies between it and the code before it, which is recovered or stands as a routine itself.
/// Without filler, a return or a table precedes it, and it uses a known entry or an import.
/// After a jump, it is itself a jump to a known entry.
pub(in crate::recovery) fn collect(
    code: &RecoveredCode<'_>,
    memory: &mut RoutineMemory,
    budget: &mut PassBudget<'_>,
) -> Result<Seeds, PassStop> {
    let mut discovered = Seeds::new();
    for section in code.image.sections() {
        if section.permissions().executable() {
            collect_section(code, section, memory, &mut discovered, budget)?;
        }
    }
    Ok(discovered)
}

fn collect_section(
    code: &RecoveredCode<'_>,
    section: &Section,
    memory: &mut RoutineMemory,
    discovered: &mut Seeds,
    budget: &mut PassBudget<'_>,
) -> Result<(), PassStop> {
    let bytes = code.image.section_bytes(code.bytes, section);
    let start = section.runtime_range().start().get();
    let (boundary, routine, filler) = (code.boundary(), code.routine(), code.filler());
    // The walk goes up through the section, so it reads the instructions beside it in one pass.
    let mut instructions = code
        .instructions
        .range(section.runtime_range().start()..)
        .peekable();
    let mut offset = 0;
    let mut before = Preceding::Unknown;
    while offset < bytes.len() {
        budget.checkpoint()?;
        let address = VirtualAddress::new(start + offset as u64);
        while instructions
            .next_if(|(start, _)| **start < address)
            .is_some()
        {}
        let instruction = instructions
            .peek()
            .filter(|(start, _)| **start == address)
            .map(|(_, instruction)| *instruction);
        let known_end = instruction
            .map(|instruction| end(address, instruction))
            .or_else(|| code.switch_data.end_of_part_at(address));
        if let Some(known_end) = known_end {
            offset += usize::try_from(known_end.get() - address.get()).unwrap_or(1);
            let flow = instruction.and_then(DecodedInstruction::control_flow);
            before = match flow {
                None | Some(ControlFlow::Return) => Preceding::End,
                Some(ControlFlow::DirectJump(_)) => Preceding::Jump,
                Some(_) => Preceding::OpenCode,
            };
            continue;
        }
        if before != Preceding::Unknown
            && let Some(length) = filler.length_at(address)
        {
            offset += length;
            before = Preceding::CodeThenFiller;
            continue;
        }
        if matches!(before, Preceding::Unknown | Preceding::OpenCode) || !boundary.opens(address) {
            offset += 1;
            before = Preceding::Unknown;
            continue;
        }
        let end = match memory.unsupported_end(address, code.seeds) {
            Some(end) => Some(end),
            None => match routine.read_once(address, memory, budget)? {
                None => memory.refused_block_end(address),
                Some(found) => {
                    let is_block = found.shows(RoutineFact::JoinsKnownCode)
                        || found.shows(RoutineFact::EnteredByBranch)
                            && !boundary.follows_linker_filler(address);
                    if !is_block && is_supported(before, address, &found, memory) {
                        seeds::insert(
                            discovered,
                            address,
                            SeedOrigin::UnreachedCode,
                            None,
                            budget,
                        )?;
                    } else {
                        memory.await_support(address, found.end, found.awaited, budget)?;
                    }
                    Some(found.end)
                }
            },
        };
        offset += end.map_or(1, |end| {
            usize::try_from(end.get() - address.get()).unwrap_or(1)
        });
        before = if end.is_some() {
            Preceding::End
        } else {
            Preceding::Unknown
        };
    }
    Ok(())
}

/// Whether what lies before a routine tells it from an inner block that only data leads to.
fn is_supported(
    before: Preceding,
    address: VirtualAddress,
    found: &Routine,
    memory: &RoutineMemory,
) -> bool {
    match before {
        Preceding::Unknown | Preceding::OpenCode => false,
        Preceding::Jump => found.shows(RoutineFact::IsJumpToKnownEntry),
        Preceding::End => {
            found.shows(RoutineFact::UsesKnownEntry)
                && found.shows(RoutineFact::KeepsItsOwnStack)
                && found.shows(RoutineFact::Leaves)
                && !found.shows(RoutineFact::RunsIntoEntry)
        }
        Preceding::CodeThenFiller => {
            found.shows(RoutineFact::UsesKnownEntry)
                // An aligned target already deferred by the data search needs its neighbours
                // checked first. A register argument alone says nothing against an isolated routine.
                || address.get().is_multiple_of(routines::FUNCTION_ALIGNMENT)
                    && !memory.awaits_slot_check(address)
        }
    }
}

/// What lies before the current byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Preceding {
    /// Bytes without a meaning yet.
    Unknown,
    /// A return, a switch table or a routine this scan has read.
    End,
    /// A jump, after which the function can hold other blocks, and a table of jumps its next entry.
    Jump,
    /// Another instruction, after which the function can hold blocks that nothing recovered leads to.
    OpenCode,
    /// One of the two, then filler only.
    CodeThenFiller,
}
