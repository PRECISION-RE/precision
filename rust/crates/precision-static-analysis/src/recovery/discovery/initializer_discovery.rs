mod constants;
pub(in crate::recovery) use constants::INITIALIZER_IMPORT_NAMES;

use super::super::{
    seeds::{self, Seeds},
    transfer_resolver::TransferResolver,
};
use super::metadata_coverage::MetadataCoverage;
use crate::{SeedOrigin, TransferDestination};
use bon::Builder;
use precision_binary_model::VirtualAddress;
use precision_decoder::{ControlFlow, DecodedInstruction};
use precision_loader::LoadedImage;
use precision_pass_host::{PassBudget, PassStop};
use std::collections::{BTreeMap, BTreeSet};

/// Initializer-table hypotheses from encoded arguments and declared imported calls.
#[derive(Debug, Builder)]
pub(in crate::recovery) struct InitializerDiscovery<'a> {
    image: &'a LoadedImage,
    bytes: &'a [u8],
    instructions: &'a BTreeMap<VirtualAddress, DecodedInstruction>,
    seeds: &'a Seeds,
    import_slots: &'a BTreeSet<VirtualAddress>,
}

impl InitializerDiscovery<'_> {
    pub(in crate::recovery) fn collect(
        &self,
        inspected_calls: &mut BTreeSet<VirtualAddress>,
        budget: &mut PassBudget<'_>,
    ) -> Result<Seeds, PassStop> {
        let mut discovered = Seeds::new();
        if self.import_slots.is_empty() {
            return Ok(discovered);
        }
        let mut resolver = None;
        let mut metadata = None;
        let mut branch_entries = None;
        for (&call, instruction) in self.instructions {
            budget.checkpoint()?;
            if inspected_calls.contains(&call)
                || !matches!(
                    instruction.control_flow(),
                    Some(ControlFlow::DirectCall(_) | ControlFlow::IndirectCall(_))
                )
            {
                continue;
            }
            budget.charge::<VirtualAddress>(0)?;
            inspected_calls.insert(call);
            let Some((start_address, start_push)) = self.previous_push(call) else {
                continue;
            };
            let Some((_, end_push)) = self.previous_push(start_address) else {
                continue;
            };
            if branch_entries.is_none() {
                branch_entries = Some(self.branch_entries(budget)?);
            }
            if [start_address, call].into_iter().any(|address| {
                self.seeds.contains_key(&address)
                    || branch_entries
                        .as_ref()
                        .is_some_and(|entries| entries.contains(&address))
            }) {
                continue;
            }
            if resolver.is_none() {
                resolver = Some(
                    TransferResolver::builder()
                        .instructions(self.instructions)
                        .image(self.image)
                        .budget(budget)
                        .build()?,
                );
            }
            let Some(resolution) = resolver
                .as_ref()
                .map(|resolver| resolver.resolve(call, budget))
                .transpose()?
                .flatten()
            else {
                continue;
            };
            let TransferDestination::ImportSlot(slot) = resolution.destination else {
                continue;
            };
            if !self.import_slots.contains(&slot) {
                continue;
            }
            if metadata.is_none() {
                metadata = Some(MetadataCoverage::collect(self.image, budget)?);
            }
            let Some(metadata) = metadata.as_ref() else {
                continue;
            };
            self.table_entries(start_push, end_push, metadata, &mut discovered, budget)?;
        }
        Ok(discovered)
    }

    fn previous_push(&self, next: VirtualAddress) -> Option<(VirtualAddress, u32)> {
        let (&address, instruction) = self.instructions.range(..next).next_back()?;
        if instruction.control_flow() != Some(ControlFlow::Next)
            || address
                .get()
                .checked_add(u64::from(instruction.length().get()))?
                != next.get()
        {
            return None;
        }
        Some((address, instruction.typed().pushed_immediate()?))
    }

    fn branch_entries(
        &self,
        budget: &mut PassBudget<'_>,
    ) -> Result<BTreeSet<VirtualAddress>, PassStop> {
        let mut entries = BTreeSet::new();
        for instruction in self.instructions.values() {
            budget.checkpoint()?;
            if let Some(target) = instruction
                .control_flow()
                .and_then(ControlFlow::direct_target)
                && !entries.contains(&target)
            {
                budget.charge::<VirtualAddress>(0)?;
                entries.insert(target);
            }
        }
        Ok(entries)
    }

    fn table_entries(
        &self,
        start: u32,
        end: u32,
        metadata: &MetadataCoverage,
        discovered: &mut Seeds,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), PassStop> {
        if start > end
            || !(start as usize).is_multiple_of(size_of::<u32>())
            || !(end as usize).is_multiple_of(size_of::<u32>())
        {
            return Ok(());
        }
        let start = VirtualAddress::new(u64::from(start));
        let Some(table) = usize::try_from(u64::from(end) - start.get())
            .ok()
            .and_then(|length| self.image.mapped_bytes_at(self.bytes, start)?.get(..length))
        else {
            return Ok(());
        };
        let admission = super::entry_admission::EntryAdmission::builder()
            .image(self.image)
            .bytes(self.bytes)
            .instructions(self.instructions)
            .seeds(self.seeds)
            .metadata(metadata)
            .build();
        for (index, encoded) in table
            .as_chunks::<{ size_of::<u32>() }>()
            .0
            .iter()
            .enumerate()
        {
            budget.checkpoint()?;
            let target = VirtualAddress::new(u64::from(u32::from_le_bytes(*encoded)));
            if target.get() == 0 || !admission.permits(target) {
                continue;
            }
            let Some(slot) = index
                .checked_mul(size_of::<u32>())
                .and_then(|offset| u64::try_from(offset).ok())
                .and_then(|offset| start.get().checked_add(offset))
                .map(VirtualAddress::new)
            else {
                continue;
            };
            seeds::insert(
                discovered,
                target,
                SeedOrigin::InitializerTable,
                Some(slot),
                budget,
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
