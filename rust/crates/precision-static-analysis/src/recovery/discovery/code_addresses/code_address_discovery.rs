use std::collections::{BTreeMap, BTreeSet};

use precision_binary_model::VirtualAddress;
use precision_decoder::DecodedInstruction;
use precision_loader::LoadedImage;
use precision_pass_host::{PassBudget, PassStop};

use super::super::{
    super::{
        graph::instruction_graph::end,
        seeds::{self, Seeds},
    },
    inner_blocks::InnerBlocks,
    instruction_coverage,
    recovered_code::RecoveredCode,
    routines::{BoundaryStrength, RoutineFact, RoutineMemory},
};
use super::{
    constants::{FEWEST_INNER_NEIGHBOURS, MOST_NEIGHBOURS, SLOT_DISTANCE},
    stored_addresses,
};
use crate::{SeedEvidence, SeedOrigin};

/// Entries stated by the executable addresses that data holds and that instructions copy.
///
/// Such a value alone is no evidence of a function: it can be a number, a piece of text or an inner block.
/// It becomes one when a function can start at the address and the code there stands as a routine.
#[derive(Debug)]
pub(in crate::recovery) struct CodeAddressDiscovery {
    /// Data slots by the address they hold.
    stored: BTreeMap<VirtualAddress, Vec<VirtualAddress>>,
    /// The address each data slot holds.
    slots: BTreeMap<VirtualAddress, VirtualAddress>,
    /// Slots that are ruled out by the evidence of this round.
    refuted: BTreeSet<VirtualAddress>,
    /// Fields the loader adjusts, for an image that states them.
    relocated: Option<BTreeSet<VirtualAddress>>,
}

impl CodeAddressDiscovery {
    /// Reads the data sections once.
    pub(in crate::recovery) fn new(
        image: &LoadedImage,
        bytes: &[u8],
        budget: &mut PassBudget<'_>,
    ) -> Result<Self, PassStop> {
        let stored = stored_addresses::collect(image, bytes, budget)?;
        let mut slots = BTreeMap::new();
        for (target, holders) in &stored {
            for slot in holders {
                budget.charge_storage::<(VirtualAddress, VirtualAddress)>(0)?;
                slots.insert(*slot, *target);
            }
        }
        Ok(Self {
            stored,
            slots,
            refuted: BTreeSet::new(),
            relocated: stored_addresses::relocated_fields(image, budget)?,
        })
    }

    /// Entries the recovered code allows so far, each with every slot and instruction that states it.
    ///
    /// A new entry needs a boundary that is not below `weakest`.
    /// Code that takes the accumulator needs a strong boundary or a frame and an argument it releases.
    /// The last search can then distinguish such functions from a run of dependent switch cases.
    /// A slot or an instruction that already supports the entry in a more precise way is not repeated.
    pub(in crate::recovery) fn collect(
        &self,
        code: &RecoveredCode<'_>,
        weakest: BoundaryStrength,
        memory: &mut RoutineMemory,
        budget: &mut PassBudget<'_>,
    ) -> Result<Seeds, PassStop> {
        let written = self.written_addresses(code, memory, budget)?;
        let stored = self.stored.iter().flat_map(|(target, slots)| {
            slots
                .iter()
                .filter(|slot| !self.refuted.contains(slot))
                .map(|slot| (*target, SeedOrigin::StoredAddress, *slot))
        });
        let written = written
            .into_iter()
            .map(|(target, instruction)| (target, SeedOrigin::OperandAddress, instruction));
        let (boundary, routine) = (code.boundary(), code.routine());
        let mut discovered = Seeds::new();
        for (target, origin, source) in stored.chain(written) {
            budget.checkpoint()?;
            if let Some(known) = code.seeds.get(&target) {
                let restated = |evidence: &SeedEvidence| evidence.source == Some(source);
                if known.iter().any(restated) {
                    continue;
                }
            } else if !discovered.contains_key(&target) {
                let is_last_search = weakest == BoundaryStrength::Weak;
                let Some(strength) = boundary.strength(target) else {
                    continue;
                };
                let deferred =
                    origin == SeedOrigin::StoredAddress && memory.awaits_slot_check(target);
                let accepted = match strength {
                    BoundaryStrength::Strong => is_last_search || !deferred,
                    BoundaryStrength::Weak => is_last_search && !deferred,
                };
                if !accepted {
                    continue;
                }
                let Some(found) = routine.read_once(target, memory, budget)? else {
                    continue;
                };
                // An isolated function can also take a register alongside its stack arguments.
                if origin == SeedOrigin::StoredAddress
                    && found.shows(RoutineFact::TakesAccumulator)
                    && !(found.returns_over_arguments() && boundary.follows_linker_filler(target))
                {
                    if !deferred {
                        memory.defer_slot_check(target, budget)?;
                    }
                    if !is_last_search || strength == BoundaryStrength::Weak {
                        continue;
                    }
                }
            }
            seeds::insert(&mut discovered, target, origin, Some(source), budget)?;
        }
        if weakest == BoundaryStrength::Weak {
            // Read the whole run before judging any slot. A case that returns a constant
            // can stand on its own even though the other cases need their caller's value.
            // Reconsider these slots if later searches find a boundary or an independent entry.
            let dependent = |value: &VirtualAddress| {
                memory.awaits_slot_check(*value)
                    && !code.seeds.contains_key(value)
                    && boundary.strength(*value) == Some(BoundaryStrength::Weak)
            };
            discovered.retain(|_, evidence| {
                evidence.retain(|item| {
                    item.origin != SeedOrigin::StoredAddress
                        || !item
                            .source
                            .is_some_and(|slot| self.lies_among_inner_addresses(slot, dependent))
                });
                !evidence.is_empty()
            });
        }
        Ok(discovered)
    }

    /// Reconsiders slots after new calls have taught the search which registers must be saved.
    /// A refusal about a neighbouring routine can cease to hold under the new convention.
    /// A slot belongs to a switch, or lies in a run of values that mostly point past the entries of the code.
    /// Such a run is a table of numbers, whose values reach any byte, or the table of a switch without its jump.
    pub(in crate::recovery) fn refute_slots(
        &mut self,
        code: &RecoveredCode<'_>,
        blocks: &InnerBlocks<'_>,
        memory: &RoutineMemory,
        budget: &mut PassBudget<'_>,
    ) -> Result<&BTreeSet<VirtualAddress>, PassStop> {
        // A jump can end in a separate function. Only confirmed inner addresses count against a slot.
        let is_inner = |value: &VirtualAddress| {
            !code.seeds.contains_key(value)
                && (blocks.holds(*value)
                    || memory.refuses(*value)
                    || instruction_coverage::contains_interior(code.instructions, *value))
        };
        for slot in self.slots.keys() {
            budget.checkpoint()?;
            if code.switch_data.has_slot(*slot) || self.lies_among_inner_addresses(*slot, is_inner)
            {
                if !self.refuted.contains(slot) {
                    budget.charge_storage::<VirtualAddress>(0)?;
                    self.refuted.insert(*slot);
                }
            } else {
                self.refuted.remove(slot);
            }
        }
        Ok(&self.refuted)
    }

    /// Whether at least two neighbours of a slot are inner addresses, and more than are not.
    fn lies_among_inner_addresses(
        &self,
        slot: VirtualAddress,
        is_inner: impl Fn(&VirtualAddress) -> bool,
    ) -> bool {
        let after = self.slots.range(slot..).skip(1);
        let before = self.slots.range(..slot).rev();
        let after = (1..=MOST_NEIGHBOURS)
            .zip(after)
            .take_while(|(step, (address, _))| address.get() == slot.get() + step * SLOT_DISTANCE);
        let before = (1..=MOST_NEIGHBOURS)
            .zip(before)
            .take_while(|(step, (address, _))| address.get() + step * SLOT_DISTANCE == slot.get());
        let (inner, others) =
            after
                .chain(before)
                .fold((0, 0), |(inner, others), (_, (_, value))| {
                    if is_inner(value) {
                        (inner + 1, others)
                    } else {
                        (inner, others + 1)
                    }
                });
        inner >= FEWEST_INNER_NEIGHBOURS && inner > others
    }

    /// Executable addresses that instructions copy, each with its instruction.
    ///
    /// The handler that a function links into the chain of exception frames is refused.
    /// It runs with the frame of that function, and a description of the chain states it when it is a function.
    fn written_addresses(
        &self,
        code: &RecoveredCode<'_>,
        memory: &mut RoutineMemory,
        budget: &mut PassBudget<'_>,
    ) -> Result<Vec<(VirtualAddress, VirtualAddress)>, PassStop> {
        let mut written = Vec::new();
        for (&address, instruction) in code.instructions {
            budget.checkpoint()?;
            let Some(target) = instruction
                .typed()
                .copied_immediate()
                .map(|value| VirtualAddress::new(u64::from(value)))
            else {
                continue;
            };
            if code.image.executable_bytes_at(code.bytes, target).is_none()
                || !self.states_an_address(address, instruction)
            {
                continue;
            }
            if links_an_exception_frame(code.instructions, end(address, instruction)) {
                if !memory.refuses(target) {
                    memory.refuse(target, budget)?;
                }
            } else {
                budget.charge_storage::<(VirtualAddress, VirtualAddress)>(0)?;
                written.push((target, address));
            }
        }
        Ok(written)
    }

    /// Whether the relocations of the image, when it has some, adjust the immediate of the instruction.
    fn states_an_address(&self, address: VirtualAddress, instruction: &DecodedInstruction) -> bool {
        let Some(relocated) = &self.relocated else {
            return true;
        };
        instruction
            .typed()
            .byte_fields()
            .and_then(precision_decoder::InstructionByteFields::immediate)
            .is_some_and(|field| {
                relocated.contains(&VirtualAddress::new(
                    address.get().saturating_add(field.offset().get()),
                ))
            })
    }
}

/// Whether one of the two instructions from `address` on uses the chain of exception frames.
fn links_an_exception_frame(
    instructions: &BTreeMap<VirtualAddress, DecodedInstruction>,
    address: VirtualAddress,
) -> bool {
    let uses_chain = |instruction: &DecodedInstruction| {
        instruction.typed().accesses_thread_block() == Some(true)
    };
    instructions.get(&address).is_some_and(|instruction| {
        uses_chain(instruction)
            || instructions
                .get(&end(address, instruction))
                .is_some_and(uses_chain)
    })
}
