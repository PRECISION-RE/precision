use std::collections::{BTreeMap, BTreeSet};

use precision_binary_model::VirtualAddress;
use precision_decoder::X86RegisterSet;
use precision_loader::LoadedImage;
use precision_pass_host::{PassBudget, PassStop};

use super::super::super::seeds::Seeds;
use super::register_convention::{KEPT_REGISTERS, RegisterConvention};

/// What the searches know of the addresses they have read, and what they may still read.
///
/// No address is read again without a reason, and the work of all readings together has one limit.
/// A crafted image can otherwise ask for thousands of instructions with each of its bytes.
#[derive(Debug)]
pub(in crate::recovery) struct RoutineMemory {
    /// Addresses that are no function.
    refused: BTreeMap<VirtualAddress, Refusal>,
    /// Routines that nothing supported when they were read.
    unsupported: BTreeMap<VirtualAddress, UnsupportedRoutine>,
    /// Stored addresses whose code uses the caller's accumulator. Their slots await the last search.
    deferred_slots: BTreeSet<VirtualAddress>,
    /// Destinations of the conditional branches that the readings have met.
    branch_targets: BTreeSet<VirtualAddress>,
    /// Whether each called routine leaves another stack or frame than it found.
    pub(super) frame_helpers: BTreeMap<VirtualAddress, bool>,
    /// The registers that functions keep, by the code recovered so far.
    pub(in crate::recovery) convention: RegisterConvention,
    instructions_left: u64,
    stopped_at: Option<VirtualAddress>,
}

/// Why an address is no function.
#[derive(Debug, Clone, Copy)]
enum Refusal {
    /// No code of a function stands there.
    NoRoutine,
    /// The code uses its caller as a block of a function does.
    Block {
        end: VirtualAddress,
        /// Registers the code was asked to keep.
        kept: X86RegisterSet,
    },
}

/// A routine that stands, but whose place alone does not make it a function.
#[derive(Debug)]
struct UnsupportedRoutine {
    end: VirtualAddress,
    /// Entries that would support it.
    awaited: Vec<VirtualAddress>,
}

impl RoutineMemory {
    pub(in crate::recovery) fn new(
        image: &LoadedImage,
        bytes: &[u8],
        instructions_per_byte: u64,
    ) -> Self {
        let executable = image
            .sections()
            .iter()
            .filter(|section| section.permissions().executable())
            .map(|section| image.section_bytes(bytes, section).len() as u64)
            .fold(0_u64, u64::saturating_add);
        Self {
            refused: BTreeMap::new(),
            unsupported: BTreeMap::new(),
            deferred_slots: BTreeSet::new(),
            branch_targets: BTreeSet::new(),
            frame_helpers: BTreeMap::new(),
            convention: RegisterConvention::default(),
            instructions_left: executable.saturating_mul(instructions_per_byte),
            stopped_at: None,
        }
    }

    /// Takes one instruction from what may still be read; the answer is whether there was one.
    pub(super) fn take_instruction(&mut self, address: VirtualAddress) -> bool {
        if self.instructions_left == 0 {
            self.stopped_at.get_or_insert(address);
            return false;
        }
        self.instructions_left -= 1;
        true
    }

    /// Records that a limit stopped the searches; the first address stays.
    pub(in crate::recovery) fn stop_at(&mut self, address: VirtualAddress) {
        self.stopped_at.get_or_insert(address);
    }

    /// Where the limit stopped the readings, when it did.
    pub(in crate::recovery) const fn stopped_at(&self) -> Option<VirtualAddress> {
        self.stopped_at
    }

    /// Whether the code at `address` is known to be no function.
    ///
    /// A block refused while its program seemed to keep more registers is read again.
    pub(in crate::recovery) fn refuses(&self, address: VirtualAddress) -> bool {
        match self.refused.get(&address) {
            None => false,
            Some(Refusal::NoRoutine) => true,
            Some(Refusal::Block { kept, .. }) => {
                let now = self.convention.kept_around(address);
                KEPT_REGISTERS
                    .into_iter()
                    .all(|register| !kept.contains(register) || now.contains(register))
            }
        }
    }

    pub(in crate::recovery) fn refuse(
        &mut self,
        address: VirtualAddress,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), PassStop> {
        budget.charge::<(VirtualAddress, Refusal)>(0)?;
        self.refused.insert(address, Refusal::NoRoutine);
        Ok(())
    }

    /// Refuses the block of a function that starts at `address` and ends at `end`.
    pub(super) fn refuse_block(
        &mut self,
        address: VirtualAddress,
        end: VirtualAddress,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), PassStop> {
        budget.charge::<(VirtualAddress, Refusal)>(0)?;
        let kept = self.convention.kept_around(address);
        self.refused.insert(address, Refusal::Block { end, kept });
        Ok(())
    }

    /// The end of the block at a refused address, when the code there reads as one.
    pub(in crate::recovery) fn refused_block_end(
        &self,
        address: VirtualAddress,
    ) -> Option<VirtualAddress> {
        match self.refused.get(&address) {
            Some(Refusal::Block { end, .. }) => Some(*end),
            Some(Refusal::NoRoutine) | None => None,
        }
    }

    pub(super) fn keep_branch_targets(
        &mut self,
        targets: &[VirtualAddress],
        budget: &mut PassBudget<'_>,
    ) -> Result<(), PassStop> {
        for target in targets {
            budget.charge_storage::<VirtualAddress>(0)?;
            self.branch_targets.insert(*target);
        }
        Ok(())
    }

    /// Whether a conditional branch found in an earlier reading leads to the instruction at this address.
    pub(super) fn is_branched_to(&self, address: VirtualAddress) -> bool {
        self.branch_targets.contains(&address)
    }

    /// Does a stored address still need the search that distinguishes register arguments from cases?
    pub(in crate::recovery) fn awaits_slot_check(&self, address: VirtualAddress) -> bool {
        self.deferred_slots.contains(&address)
    }

    pub(in crate::recovery) fn defer_slot_check(
        &mut self,
        address: VirtualAddress,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), PassStop> {
        budget.charge::<VirtualAddress>(0)?;
        self.deferred_slots.insert(address);
        Ok(())
    }

    /// Keeps a routine until one of the `awaited` entries is known.
    pub(in crate::recovery) fn await_support(
        &mut self,
        address: VirtualAddress,
        end: VirtualAddress,
        awaited: Vec<VirtualAddress>,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), PassStop> {
        budget.charge::<(VirtualAddress, UnsupportedRoutine)>(size_of_val(awaited.as_slice()))?;
        self.unsupported
            .insert(address, UnsupportedRoutine { end, awaited });
        Ok(())
    }

    /// The end of the routine at `address`, when it was read and nothing it awaits is known yet.
    pub(in crate::recovery) fn unsupported_end(
        &self,
        address: VirtualAddress,
        seeds: &Seeds,
    ) -> Option<VirtualAddress> {
        self.unsupported
            .get(&address)
            .filter(|routine| {
                !routine
                    .awaited
                    .iter()
                    .any(|entry| seeds.contains_key(entry))
            })
            .map(|routine| routine.end)
    }
}
