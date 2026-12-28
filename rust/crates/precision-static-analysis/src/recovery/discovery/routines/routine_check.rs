use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use bon::Builder;
use precision_binary_model::VirtualAddress;
use precision_decoder::{
    ControlFlow, DecodedInstruction, Decoder, TypedInstruction, X86RegisterSet,
};
use precision_loader::LoadedImage;
use precision_pass_host::{PassBudget, PassStop};

use super::super::{super::seeds::Seeds, instruction_coverage};
use super::{
    Routine, RoutineFact, RoutineMemory, SwitchData,
    callee_cleanup::callee_cleanup,
    caller_state::CallerState,
    constants::{MAX_AWAITED_ENTRIES, MAX_CHECKED_INSTRUCTIONS, MAX_HELPER_INSTRUCTIONS},
    filler::{Filler, is_alignment},
    stack_visit::StackVisit,
};

/// Reads the code at an address as a routine of its own, without recovering it.
#[derive(Debug, Clone, Copy, Builder)]
pub(in crate::recovery) struct RoutineCheck<'a> {
    image: &'a LoadedImage,
    bytes: &'a [u8],
    decoder: &'a dyn Decoder,
    instructions: &'a BTreeMap<VirtualAddress, DecodedInstruction>,
    seeds: &'a Seeds,
    switch_data: &'a SwitchData,
    import_slots: &'a BTreeSet<VirtualAddress>,
}

/// One instruction still to read, with what the code has done to its caller until there.
#[derive(Debug, Clone, Copy)]
struct Step {
    address: VirtualAddress,
    state: CallerState,
    way: Way,
}

/// How execution comes to an instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    /// From the instruction before it.
    Falls,
    /// From a branch, or from the caller.
    Jumps,
    /// From a call that returns, if it does.
    Returns,
}

/// What one reading has gathered so far.
#[derive(Debug)]
struct Reading {
    pending: Vec<Step>,
    /// End and incoming stack frame of each instruction, by its start.
    instructions: BTreeMap<VirtualAddress, StackVisit>,
    facts: BTreeSet<RoutineFact>,
    awaited: Vec<VirtualAddress>,
    branch_targets: Vec<VirtualAddress>,
}

impl Reading {
    fn from(entry: VirtualAddress, kept: X86RegisterSet) -> Self {
        Self {
            pending: vec![Step {
                address: entry,
                state: CallerState::at_entry(kept),
                way: Way::Jumps,
            }],
            instructions: BTreeMap::new(),
            facts: BTreeSet::new(),
            awaited: Vec::new(),
            branch_targets: Vec::new(),
        }
    }

    fn note(&mut self, fact: RoutineFact, holds: bool) {
        if holds {
            self.facts.insert(fact);
        }
    }

    fn go_on(&mut self, address: VirtualAddress, state: CallerState, way: Way) {
        self.pending.push(Step {
            address,
            state,
            way,
        });
    }

    /// The routine, when a path leaves or calls and the instructions agree on their boundaries.
    fn finish(mut self, entry: VirtualAddress) -> Option<Routine> {
        let boundaries_agree = self
            .instructions
            .iter()
            .zip(self.instructions.keys().skip(1))
            .all(|((_, visit), next)| visit.end <= *next);
        let end = self
            .instructions
            .range(entry..)
            .try_fold(entry, |end, (start, visit)| {
                if *start == end {
                    Ok(visit.end)
                } else {
                    Err(end)
                }
            })
            .unwrap_or_else(|end| end);
        let is_one_jump =
            self.instructions.len() == 1 && self.facts.contains(&RoutineFact::UsesKnownEntry);
        self.note(RoutineFact::IsJumpToKnownEntry, is_one_jump);
        let acts =
            self.facts.contains(&RoutineFact::Leaves) || self.facts.contains(&RoutineFact::Calls);
        self.branch_targets
            .retain(|target| !(entry..end).contains(target));
        (acts && boundaries_agree).then_some(Routine {
            facts: self.facts,
            end,
            branch_targets: self.branch_targets,
            awaited: self.awaited,
        })
    }
}

impl RoutineCheck<'_> {
    /// The routine from `entry`, or nothing when the code there does not stand as one.
    ///
    /// Every path decodes, on instruction boundaries that agree with each other and with the recovered code.
    /// Every encoded destination is executable, and a path returns, jumps away or calls.
    /// Bytes that only run on into a known entry are no routine.
    /// The code does not start with an alignment instruction, except the one that leaves room for a patch.
    /// A jump over the filler behind it is such an instruction.
    pub(in crate::recovery) fn read(
        &self,
        entry: VirtualAddress,
        memory: &mut RoutineMemory,
        budget: &mut PassBudget<'_>,
    ) -> Result<Option<Routine>, PassStop> {
        if self.starts_with_zeros(entry) {
            return Ok(None);
        }
        let mut reading = Reading::from(entry, memory.convention.kept_around(entry));
        reading.note(RoutineFact::EnteredByBranch, memory.is_branched_to(entry));
        let mut single_path = true;
        while let Some(step) = reading.pending.pop() {
            budget.checkpoint()?;
            let address = step.address;
            // Where the call never returns, what follows it is the code of another function.
            if step.way == Way::Returns
                && self.instructions.contains_key(&address)
                && !self.instructions.contains_key(&entry)
            {
                continue;
            }
            if address != entry && self.seeds.contains_key(&address) {
                if step.way == Way::Jumps {
                    reading.note(RoutineFact::Leaves, true);
                    reading.note(RoutineFact::UsesKnownEntry, true);
                } else {
                    reading.note(RoutineFact::RunsIntoEntry, true);
                }
                continue;
            }
            if reading.instructions.contains_key(&address) {
                continue;
            }
            if reading.instructions.len() == MAX_CHECKED_INSTRUCTIONS {
                break;
            }
            if !memory.take_instruction(address) {
                return Ok(None);
            }
            let Some((instruction, end)) = self.instruction_at(address) else {
                return Ok(None);
            };
            if address == entry
                && (is_alignment(&instruction) || self.skips_filler(&instruction, end))
            {
                return Ok(None);
            }
            reading.instructions.insert(
                address,
                StackVisit::new(end, step.state.stack(), &instruction),
            );
            if single_path
                && !matches!(
                    instruction.control_flow(),
                    Some(ControlFlow::Next | ControlFlow::DirectJump(_))
                )
            {
                single_path = false;
                // A new entry into this dispatch would bypass the guard of the earlier path.
                // A shared return or a branch further inside a function gives no such evidence.
                if matches!(
                    instruction.switch_instruction(),
                    Some(precision_decoder::SwitchInstruction::Dispatch { .. })
                ) {
                    reading.note(
                        RoutineFact::EnteredByBranch,
                        reading
                            .instructions
                            .keys()
                            .any(|start| memory.is_branched_to(*start)),
                    );
                }
            }
            let is_joined = address != entry && self.instructions.contains_key(&address);
            reading.note(RoutineFact::JoinsKnownCode, is_joined);
            if !self.follow(&instruction, end, step.state, &mut reading, memory, budget)? {
                return Ok(None);
            }
        }
        Ok(reading.finish(entry))
    }

    /// Reads what one instruction does to the caller and where it leads; the answer is whether a routine can hold it.
    fn follow(
        &self,
        instruction: &TypedInstruction,
        end: VirtualAddress,
        before: CallerState,
        reading: &mut Reading,
        memory: &mut RoutineMemory,
        budget: &mut PassBudget<'_>,
    ) -> Result<bool, PassStop> {
        let Some(flow) = instruction.control_flow() else {
            return Ok(false);
        };
        let state = before.after(instruction);
        reading.note(
            RoutineFact::TakesAccumulator,
            before.takes_accumulator(instruction),
        );
        reading.note(RoutineFact::MisusesItsCaller, state.is_none());
        let state = state.unwrap_or_else(CallerState::after_frame_helper);
        reading.note(RoutineFact::KeepsItsOwnStack, state.holds_stack());
        let target = flow.direct_target();
        if let Some(target) = target {
            if self.image.executable_bytes_at(self.bytes, target).is_none() {
                return Ok(false);
            }
            if !self.seeds.contains_key(&target) && reading.awaited.len() < MAX_AWAITED_ENTRIES {
                reading.awaited.push(target);
            }
        }
        match flow {
            ControlFlow::Next => reading.go_on(end, state, Way::Falls),
            ControlFlow::ConditionalBranch(target) => {
                reading.branch_targets.push(target);
                reading.go_on(target, state, Way::Jumps);
                let exit = StackVisit::on_fallthrough(
                    &reading.instructions,
                    target,
                    end,
                    instruction,
                    state.stack(),
                );
                reading.note(RoutineFact::MisusesItsCaller, exit.is_none());
                if let Some(frame) = exit {
                    reading.go_on(end, state.with_stack(frame), Way::Falls);
                }
            }
            ControlFlow::DirectJump(target) => reading.go_on(target, state, Way::Jumps),
            ControlFlow::DirectCall(_) | ControlFlow::IndirectCall(_) => {
                let is_known = target.is_some_and(|target| self.seeds.contains_key(&target))
                    || matches!(flow, ControlFlow::IndirectCall(Some(slot)) if self.import_slots.contains(&slot));
                reading.note(RoutineFact::Calls, true);
                reading.note(RoutineFact::UsesKnownEntry, is_known);
                let state = if self.prepares_a_frame(target, memory, budget)? {
                    CallerState::after_frame_helper()
                } else {
                    let cleanup = callee_cleanup(target, self.instructions, budget)?;
                    let returned = state.after_call(cleanup);
                    reading.note(RoutineFact::MisusesItsCaller, returned.is_none());
                    returned.unwrap_or_else(CallerState::after_frame_helper)
                };
                reading.go_on(end, state, Way::Returns);
            }
            ControlFlow::Return => {
                reading.note(RoutineFact::Leaves, true);
                reading.note(RoutineFact::MisusesItsCaller, !state.can_return());
                reading.note(
                    RoutineFact::ReleasesReadArgument,
                    state.releases_read_argument(instruction),
                );
            }
            ControlFlow::IndirectJump(_) => reading.note(RoutineFact::Leaves, true),
            ControlFlow::Interrupt | ControlFlow::Exception => {}
            ControlFlow::FarTransfer => return Ok(false),
        }
        Ok(true)
    }

    /// The function from `entry`, unless `memory` refuses the address; an address without one is refused.
    pub(in crate::recovery) fn read_once(
        &self,
        entry: VirtualAddress,
        memory: &mut RoutineMemory,
        budget: &mut PassBudget<'_>,
    ) -> Result<Option<Routine>, PassStop> {
        if memory.refuses(entry) || memory.stopped_at().is_some() {
            return Ok(None);
        }
        let routine = self.read(entry, memory, budget)?;
        // An interrupted walk proves neither an entry nor a block that rules out its neighbours.
        if memory.stopped_at().is_some() {
            return Ok(None);
        }
        if let Some(routine) = &routine {
            memory.keep_branch_targets(&routine.branch_targets, budget)?;
        }
        match routine {
            Some(routine) if !routine.shows(RoutineFact::MisusesItsCaller) => Ok(Some(routine)),
            Some(block) => {
                memory.refuse_block(entry, block.end, budget)?;
                Ok(None)
            }
            None => {
                memory.refuse(entry, budget)?;
                Ok(None)
            }
        }
    }

    /// Whether the routine at `target` leaves another stack or frame than it found.
    ///
    /// Compilers call such helpers to take a large stack or to open an exception frame.
    /// One that sets the stack pointer from a register takes a stack whose size its code does not state.
    fn prepares_a_frame(
        &self,
        target: Option<VirtualAddress>,
        memory: &mut RoutineMemory,
        budget: &mut PassBudget<'_>,
    ) -> Result<bool, PassStop> {
        let Some(target) = target else {
            return Ok(false);
        };
        if let Some(known) = memory.frame_helpers.get(&target) {
            return Ok(*known);
        }
        let kept = memory.convention.kept_around(target);
        let mut pending = vec![(target, CallerState::at_entry(kept))];
        let mut visited = BTreeMap::new();
        let mut prepares = false;
        while let Some((address, state)) = pending.pop()
            && visited.len() < MAX_HELPER_INSTRUCTIONS
            && !prepares
        {
            budget.checkpoint()?;
            let Entry::Vacant(first) = visited.entry(address) else {
                continue;
            };
            if !memory.take_instruction(address) {
                return Ok(false);
            }
            let Some((instruction, end)) = self.instruction_at(address) else {
                continue;
            };
            first.insert(StackVisit::new(end, state.stack(), &instruction));
            let (Some(state), Some(flow)) = (state.after(&instruction), instruction.control_flow())
            else {
                prepares = true;
                continue;
            };
            match flow {
                ControlFlow::Next => pending.push((end, state)),
                ControlFlow::ConditionalBranch(target) => {
                    if let Some(frame) = StackVisit::on_fallthrough(
                        &visited,
                        target,
                        end,
                        &instruction,
                        state.stack(),
                    ) {
                        pending.extend([(target, state), (end, state.with_stack(frame))]);
                    } else {
                        prepares = true;
                    }
                }
                ControlFlow::DirectJump(target) => pending.push((target, state)),
                ControlFlow::DirectCall(_) | ControlFlow::IndirectCall(_) => {
                    let cleanup = callee_cleanup(flow.direct_target(), self.instructions, budget)?;
                    if let Some(after) = state.after_call(cleanup) {
                        pending.push((end, after));
                    } else {
                        prepares = true;
                    }
                }
                ControlFlow::Return => prepares = !state.can_return() || state.depth_is_unknown(),
                ControlFlow::IndirectJump(_) => prepares = state.depth_is_unknown(),
                ControlFlow::Interrupt | ControlFlow::Exception | ControlFlow::FarTransfer => {}
            }
        }
        budget.charge_storage::<(VirtualAddress, bool)>(0)?;
        memory.frame_helpers.insert(target, prepares);
        Ok(prepares)
    }

    /// Whether the instruction, which ends at `end`, only jumps over filler, as some compilers end a function.
    fn skips_filler(&self, instruction: &TypedInstruction, end: VirtualAddress) -> bool {
        let Some(ControlFlow::DirectJump(target)) = instruction.control_flow() else {
            return false;
        };
        Filler::new(self.image, self.bytes, self.decoder).fills(end, target)
    }

    /// Whether the code is a run of zeros, which decodes but is empty space.
    fn starts_with_zeros(&self, entry: VirtualAddress) -> bool {
        self.image
            .executable_bytes_at(self.bytes, entry)
            .is_some_and(|bytes| bytes.starts_with(&[0, 0]))
    }

    fn instruction_at(
        &self,
        address: VirtualAddress,
    ) -> Option<(TypedInstruction, VirtualAddress)> {
        if instruction_coverage::contains_interior(self.instructions, address)
            || self.switch_data.covers(address)
        {
            return None;
        }
        let bytes = self.image.executable_bytes_at(self.bytes, address)?;
        let instruction = self.decoder.decode_typed(bytes, address).ok()?;
        let length = instruction.length().get();
        (usize::from(length) <= bytes.len()).then_some(())?;
        let end = address.get().checked_add(u64::from(length))?;
        Some((instruction, VirtualAddress::new(end)))
    }
}
