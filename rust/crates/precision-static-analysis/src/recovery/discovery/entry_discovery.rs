use super::{
    recovered_code::RecoveredCode,
    routines::{BoundaryStrength, RoutineMemory},
};
use crate::SeedEvidence;
use precision_binary_model::VirtualAddress;
use precision_decoder::{FunctionPrologue, InstructionLength};
use precision_pass_host::{PassBudget, PassStop};
use std::collections::BTreeMap;
use std::num::NonZeroU8;

mod entry_pattern;
use entry_pattern::RequiredContext;
mod pattern_discovery_phase;
pub(in crate::recovery) use pattern_discovery_phase::PatternDiscoveryPhase;

/// Semantic frame and declared-import hypotheses outside instruction interiors.
#[derive(Debug, Clone, Copy)]
pub(in crate::recovery) struct EntryDiscovery<'a> {
    pub(in crate::recovery) code: RecoveredCode<'a>,
}

#[cfg(test)]
mod tests;

impl EntryDiscovery<'_> {
    pub(in crate::recovery) fn collect(
        &self,
        memory: &mut RoutineMemory,
        budget: &mut PassBudget<'_>,
    ) -> Result<BTreeMap<VirtualAddress, SeedEvidence>, PassStop> {
        let metadata =
            super::metadata_coverage::MetadataCoverage::collect(self.code.image, budget)?;
        let mut entries = BTreeMap::new();
        let window_length =
            usize::from(InstructionLength::longest().get()) * FunctionPrologue::MAX_INSTRUCTIONS;
        for section in self.code.image.sections() {
            budget.checkpoint()?;
            if !section.permissions().executable() {
                continue;
            }
            let bytes = self.code.image.section_bytes(self.code.bytes, section);
            let mut offset = 0;
            while let Some(remaining) = bytes
                .get(offset..)
                .filter(|remaining| !remaining.is_empty())
            {
                budget.checkpoint()?;
                let Some(address) = u64::try_from(offset)
                    .ok()
                    .and_then(|offset| section.runtime_range().start().get().checked_add(offset))
                    .map(VirtualAddress::new)
                else {
                    break;
                };
                let window = remaining
                    .get(..remaining.len().min(window_length))
                    .unwrap_or_default();
                if !self.unseeded_nonentry_byte(address, &metadata)
                    && let Some(pattern) = self.probe(window, address, memory, budget)?
                    && usize::from(pattern.length.get()) <= window.len()
                    && (self.code.seeds.contains_key(&address)
                        || !metadata.overlaps(address, pattern.length))
                    && address
                        .get()
                        .checked_add(u64::from(pattern.length.get()))
                        .is_some()
                {
                    if let std::collections::btree_map::Entry::Vacant(candidate) =
                        entries.entry(address)
                    {
                        budget.charge::<(VirtualAddress, SeedEvidence)>(0)?;
                        candidate.insert(pattern.evidence);
                    }
                    offset += usize::from(pattern.length.get());
                } else {
                    offset += 1;
                }
            }
        }
        budget.checkpoint()?;
        Ok(entries)
    }

    fn probe(
        &self,
        window: &[u8],
        address: VirtualAddress,
        memory: &mut RoutineMemory,
        budget: &mut PassBudget<'_>,
    ) -> Result<Option<entry_pattern::EntryPattern>, PassStop> {
        if let Some(pattern) = entry_pattern::EntryPattern::probe(
            self.code.decoder,
            window,
            address,
            self.code.import_slots,
        ) {
            let stands = match pattern.context {
                // A function can open a frame after other instructions, and code then runs on into the pattern.
                RequiredContext::Nothing => !self.code.boundary().is_run_into(address),
                RequiredContext::Boundary => {
                    self.code.boundary().opens(address)
                        || self.code.boundary().is_only_jumped_to(address)
                }
                RequiredContext::Routine => {
                    self.code.boundary().strength(address) == Some(BoundaryStrength::Strong)
                        && self
                            .code
                            .routine()
                            .read_once(address, memory, budget)?
                            .is_some()
                }
            };
            return Ok(stands.then_some(pattern));
        }
        let Some(registration) = precision_msvc::probe_seh4_helper_registration(
            self.code.image,
            self.code.bytes,
            self.code.decoder,
            address,
            budget,
        )?
        else {
            return Ok(None);
        };
        let Some(helper) = registration.helper else {
            return Ok(None);
        };
        let Some(call_bytes) = self
            .code
            .image
            .executable_bytes_at(self.code.bytes, registration.instruction)
        else {
            return Ok(None);
        };
        let Ok(call) = self
            .code
            .decoder
            .decode_typed(call_bytes, registration.instruction)
        else {
            return Ok(None);
        };
        let length = registration
            .instruction
            .get()
            .checked_sub(address.get())
            .and_then(|offset| offset.checked_add(u64::from(call.length().get())))
            .and_then(|length| u8::try_from(length).ok())
            .and_then(NonZeroU8::new);
        Ok(length.map(|length| {
            entry_pattern::EntryPattern::builder()
                .length(length)
                .context(RequiredContext::Nothing)
                .evidence(
                    SeedEvidence::builder()
                        .origin(crate::SeedOrigin::SehHelper)
                        .source(helper.entry)
                        .build(),
                )
                .build()
        }))
    }

    fn unseeded_nonentry_byte(
        &self,
        address: VirtualAddress,
        metadata: &super::metadata_coverage::MetadataCoverage,
    ) -> bool {
        if self.code.seeds.contains_key(&address) {
            return false;
        }
        metadata.contains(address)
            || self.code.switch_data.covers(address)
            || super::instruction_coverage::contains_interior(self.code.instructions, address)
    }
}
