use std::collections::{BTreeMap, BTreeSet};

use bon::Builder;
use precision_binary_model::VirtualAddress;
use precision_decoder::{ControlFlow, DecodedInstruction, Decoder, InstructionLength};
use precision_loader::LoadedImage;

use super::super::{
    super::{flow_facts::FlowFacts, graph::instruction_graph::end},
    instruction_coverage,
};
use super::{
    SwitchData,
    constants::{BREAKPOINT_FILLER, FUNCTION_ALIGNMENT, SHORT_JUMP_BYTES},
    filler::{Filler, is_alignment},
};

/// Decides whether what precedes an address leaves room for a function to start there.
#[derive(Debug, Clone, Copy, Builder)]
pub(in crate::recovery) struct EntryBoundary<'a> {
    image: &'a LoadedImage,
    bytes: &'a [u8],
    decoder: &'a dyn Decoder,
    instructions: &'a BTreeMap<VirtualAddress, DecodedInstruction>,
    flow_facts: FlowFacts<'a>,
    switch_data: &'a SwitchData,
    import_slots: &'a BTreeSet<VirtualAddress>,
}

/// How surely the bytes before an address belong to something that ends there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::recovery) enum BoundaryStrength {
    /// Recovered code or a table ends there, the section starts there, or filler aligns the address.
    Strong,
    /// Nothing has decoded the bytes before, and they would end code if they were code.
    Weak,
}

impl EntryBoundary<'_> {
    /// Whether a function can start at `address`.
    pub(in crate::recovery) fn opens(&self, address: VirtualAddress) -> bool {
        self.strength(address).is_some()
    }

    /// How surely a function can start at `address`, or nothing inside code or a table, or after code that goes on.
    ///
    /// Recovered code decides first.
    /// Before bytes nothing has decoded, filler, an encoded return or an encoded jump is weak evidence.
    /// The jump leads to executable code or goes through an import.
    pub(in crate::recovery) fn strength(
        &self,
        address: VirtualAddress,
    ) -> Option<BoundaryStrength> {
        if instruction_coverage::contains_interior(self.instructions, address)
            || self.switch_data.covers(address)
            || self.switch_data.can_lead_to(address) && !self.follows_linker_filler(address)
        {
            return None;
        }
        if address
            .get()
            .checked_sub(1)
            .is_some_and(|last| self.switch_data.covers(VirtualAddress::new(last)))
        {
            return Some(BoundaryStrength::Strong);
        }
        let preceding = self.preceding_bytes(address)?;
        if preceding.is_empty() {
            return Some(BoundaryStrength::Strong);
        }
        if let Some(flow) = self.preceding_flow(address)
            && !self.follows_filler_after_a_call(address)
        {
            return (!self.flow_facts.has_fallthrough(flow)).then_some(BoundaryStrength::Strong);
        }
        let filler = Filler::new(self.image, self.bytes, self.decoder);
        if filler.ends_before(address, preceding) {
            return Some(if address.get().is_multiple_of(FUNCTION_ALIGNMENT) {
                BoundaryStrength::Strong
            } else {
                BoundaryStrength::Weak
            });
        }
        let longest = usize::from(InstructionLength::longest().get());
        (1..=preceding.len().min(longest))
            .any(|length| self.is_encoded_departure(preceding, length, address))
            .then_some(BoundaryStrength::Weak)
    }

    /// Whether recovered filler ends at `address`, with a call before it.
    ///
    /// The call may never return, and the filler then lies behind the last instruction of a function.
    fn follows_filler_after_a_call(&self, address: VirtualAddress) -> bool {
        self.preceding_instruction(address)
            .is_some_and(|(_, instruction)| is_alignment(instruction.typed()))
            && matches!(
                self.flow_before_alignment(address),
                Some(ControlFlow::DirectCall(_) | ControlFlow::IndirectCall(_))
            )
    }

    /// The last instruction before a run of alignment still controls its fallthrough.
    fn flow_before_alignment(&self, mut address: VirtualAddress) -> Option<ControlFlow> {
        while let Some((before, instruction)) = self.preceding_instruction(address) {
            if !is_alignment(instruction.typed()) {
                return instruction.control_flow();
            }
            address = before;
        }
        None
    }

    /// Whether the byte before `address` is the one the linker puts between functions.
    pub(in crate::recovery) fn follows_linker_filler(&self, address: VirtualAddress) -> bool {
        self.preceding_bytes(address)
            .and_then(<[u8]>::last)
            .is_some_and(|byte| *byte == BREAKPOINT_FILLER)
    }

    /// Whether recovered code reaches `address` by a jump only, never from the instruction before it.
    pub(in crate::recovery) fn is_only_jumped_to(&self, address: VirtualAddress) -> bool {
        self.instructions.contains_key(&address)
            && self
                .preceding_flow(address)
                .is_none_or(|flow| !self.flow_facts.has_fallthrough(flow))
    }

    /// Whether a recovered instruction runs on into `address`.
    ///
    /// A call may never return. Alignment can lie after that call or inside a live function.
    pub(in crate::recovery) fn is_run_into(&self, address: VirtualAddress) -> bool {
        matches!(
            self.flow_before_alignment(address),
            Some(ControlFlow::Next | ControlFlow::ConditionalBranch(_))
        )
    }

    /// Bytes of the section before `address`, empty at its first byte.
    fn preceding_bytes(&self, address: VirtualAddress) -> Option<&[u8]> {
        let section = self.image.sections().iter().find(|section| {
            let range = section.runtime_range();
            section.permissions().executable()
                && (range.start().get()..range.end_exclusive()).contains(&address.get())
        })?;
        let offset = address.get() - section.runtime_range().start().get();
        self.image
            .section_bytes(self.bytes, section)
            .get(..usize::try_from(offset).ok()?)
    }

    /// Flow of the recovered instruction that ends at `address`.
    fn preceding_flow(&self, address: VirtualAddress) -> Option<ControlFlow> {
        self.preceding_instruction(address)?.1.control_flow()
    }

    /// The recovered instruction with a known flow that ends at `address`, with its own address.
    fn preceding_instruction(
        &self,
        address: VirtualAddress,
    ) -> Option<(VirtualAddress, &DecodedInstruction)> {
        let first = VirtualAddress::new(
            address
                .get()
                .saturating_sub(u64::from(InstructionLength::longest().get())),
        );
        self.instructions
            .range(first..address)
            .filter(|&(start, instruction)| end(*start, instruction) == address)
            .map(|(start, instruction)| (*start, instruction))
            .find(|(_, instruction)| instruction.control_flow().is_some())
    }

    /// Whether the last `length` bytes encode one instruction that execution leaves for good.
    ///
    /// That is a return, a near jump to executable code or a jump through an import.
    /// A two-byte jump is no evidence: its displacement fits any byte.
    fn is_encoded_departure(
        &self,
        preceding: &[u8],
        length: usize,
        address: VirtualAddress,
    ) -> bool {
        let Some(encoded) = preceding
            .len()
            .checked_sub(length)
            .and_then(|start| preceding.get(start..))
        else {
            return false;
        };
        let start = VirtualAddress::new(address.get().saturating_sub(length as u64));
        let Ok(instruction) = self.decoder.decode_typed(encoded, start) else {
            return false;
        };
        if usize::from(instruction.length().get()) != length {
            return false;
        }
        match instruction.control_flow() {
            Some(ControlFlow::Return) => true,
            Some(ControlFlow::DirectJump(target)) => {
                length > SHORT_JUMP_BYTES
                    && self.image.executable_bytes_at(self.bytes, target).is_some()
            }
            Some(ControlFlow::IndirectJump(Some(slot))) => self.import_slots.contains(&slot),
            _ => false,
        }
    }
}
