use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Bound,
};

use precision_binary_model::VirtualAddress;
use precision_decoder::{DecodedInstruction, SwitchInstruction};
use precision_loader::LoadedImage;
use precision_pass_host::{PassBudget, PassStop};

use super::super::{super::seeds::Seeds, instruction_coverage};
use super::constants::SLOT_BYTES;
use crate::JumpTable;

/// Bytes the indexed jumps read: addresses of inner blocks, and tables of bytes that select them.
#[derive(Debug, Default)]
pub(in crate::recovery) struct SwitchData {
    slots: BTreeSet<VirtualAddress>,
    /// Addresses that the slots of the unresolved jumps hold.
    unresolved_targets: BTreeSet<VirtualAddress>,
    /// First address after each table of bytes, by its start.
    index_tables: BTreeMap<VirtualAddress, VirtualAddress>,
}

impl SwitchData {
    /// The data of the recovered tables, and the run of addresses each unresolved dispatch starts.
    pub(in crate::recovery) fn collect(
        image: &LoadedImage,
        bytes: &[u8],
        instructions: &BTreeMap<VirtualAddress, DecodedInstruction>,
        seeds: &Seeds,
        tables: &BTreeMap<VirtualAddress, JumpTable>,
        function_jumps: &BTreeSet<VirtualAddress>,
        budget: &mut PassBudget<'_>,
    ) -> Result<Self, PassStop> {
        let mut data = Self::default();
        for table in tables.values() {
            for entry in &table.entries {
                budget.charge_storage::<VirtualAddress>(0)?;
                data.slots.insert(entry.slot);
            }
            if let (Some(start), Some(last)) = (table.index_table, table.entries.last()) {
                budget.charge_storage::<(VirtualAddress, VirtualAddress)>(0)?;
                let end = VirtualAddress::new(start.get() + u64::from(last.index) + 1);
                data.index_tables.insert(start, end);
            }
        }
        for (dispatch, instruction) in instructions {
            budget.checkpoint()?;
            if let Some(SwitchInstruction::Dispatch { table, .. }) =
                instruction.switch_instruction()
                && !tables.contains_key(dispatch)
                && !function_jumps.contains(dispatch)
            {
                let function = (
                    seeds
                        .range(..=dispatch)
                        .next_back()
                        .map(|(entry, _)| *entry),
                    seeds
                        .range((Bound::Excluded(*dispatch), Bound::Unbounded))
                        .next()
                        .map(|(entry, _)| *entry),
                );
                data.add_run(image, bytes, instructions, table, function, budget)?;
            }
        }
        Ok(data)
    }

    /// Adds the slots from `table` on that hold addresses of the `function` around the jump.
    ///
    /// The function goes from the first entry to the second, where the known ones give them.
    /// A table of other functions can follow the table, and the first recovered instruction ends it.
    /// Code can read as such addresses too: a chain of `push 0` holds the value `0x006a006a`.
    fn add_run(
        &mut self,
        image: &LoadedImage,
        bytes: &[u8],
        instructions: &BTreeMap<VirtualAddress, DecodedInstruction>,
        table: VirtualAddress,
        (entry, next): (Option<VirtualAddress>, Option<VirtualAddress>),
        budget: &mut PassBudget<'_>,
    ) -> Result<(), PassStop> {
        let run = image.mapped_bytes_at(bytes, table).unwrap_or_default();
        let offsets = (0_u64..).step_by(SLOT_BYTES);
        for (encoded, offset) in run.as_chunks::<SLOT_BYTES>().0.iter().zip(offsets) {
            let slot = VirtualAddress::new(table.get().saturating_add(offset));
            let target = VirtualAddress::new(u64::from(u32::from_le_bytes(*encoded)));
            let is_outside = entry.is_some_and(|entry| target <= entry)
                || next.is_some_and(|next| target >= next);
            if is_outside
                || image.executable_bytes_at(bytes, target).is_none()
                || instruction_coverage::overlaps(instructions, slot, SLOT_BYTES as u64)
            {
                break;
            }
            budget.charge_storage::<(VirtualAddress, VirtualAddress)>(0)?;
            self.slots.insert(slot);
            self.unresolved_targets.insert(target);
        }
        Ok(())
    }

    /// Whether a switch whose index nothing bounds can lead to `address`.
    pub(in crate::recovery) fn can_lead_to(&self, address: VirtualAddress) -> bool {
        self.unresolved_targets.contains(&address)
    }

    pub(in crate::recovery) fn has_slot(&self, slot: VirtualAddress) -> bool {
        self.slots.contains(&slot)
    }

    /// Whether the data holds the byte at `address`.
    pub(in crate::recovery) fn covers(&self, address: VirtualAddress) -> bool {
        self.end_of_part_at(address).is_some()
    }

    /// First address after the slot or the table of bytes that holds the byte at `address`.
    pub(in crate::recovery) fn end_of_part_at(
        &self,
        address: VirtualAddress,
    ) -> Option<VirtualAddress> {
        let slot_end = self
            .slots
            .range(..=address)
            .next_back()
            .map(|slot| VirtualAddress::new(slot.get().saturating_add(SLOT_BYTES as u64)));
        let index_end = self
            .index_tables
            .range(..=address)
            .next_back()
            .map(|(_, end)| *end);
        [slot_end, index_end]
            .into_iter()
            .flatten()
            .filter(|end| *end > address)
            .max()
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "synthetic fixture assertions"
)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use precision_binary_model::VirtualAddress;
    use precision_decoder::Decoder;
    use precision_decoder_iced_x86::IcedDecoder;
    use precision_fixtures::{SMALL_IMAGE_TEXT_ADDRESS, checked_pass_context, switch_image};
    use precision_loader::Loader;
    use precision_loader_object::ObjectLoader;
    use precision_pass_host::PassBudget;
    use precision_resource_bounds::ResourceBounds;

    use super::{Seeds, SwitchData};

    #[test]
    fn the_run_of_an_unresolved_dispatch_stops_at_recovered_code() {
        let mut bytes = switch_image();
        // The slot after the table also holds an executable address.
        bytes[0x28c..0x290].copy_from_slice(&0x0040_1020_u32.to_le_bytes());
        let image = ObjectLoader
            .load(&bytes, &ResourceBounds::default())
            .unwrap();
        let slots = |offsets: &[u64], entries: &[u64]| {
            let seeds: Seeds = entries
                .iter()
                .map(|offset| {
                    (
                        VirtualAddress::new(SMALL_IMAGE_TEXT_ADDRESS + offset),
                        BTreeSet::new(),
                    )
                })
                .collect();
            let instructions = offsets
                .iter()
                .map(|offset| {
                    let address = VirtualAddress::new(SMALL_IMAGE_TEXT_ADDRESS + offset);
                    let code = image.mapped_bytes_at(&bytes, address).unwrap();
                    (address, IcedDecoder.decode(code, address).unwrap())
                })
                .collect();
            let context = checked_pass_context(
                &ResourceBounds::default(),
                PassBudget::resource_declarations(),
            );
            let data = SwitchData::collect(
                &image,
                &bytes,
                &instructions,
                &seeds,
                &BTreeMap::new(),
                &BTreeSet::new(),
                &mut PassBudget::new(&context),
            );
            data.unwrap()
                .slots
                .iter()
                .map(|slot| slot.get() - SMALL_IMAGE_TEXT_ADDRESS)
                .collect::<Vec<_>>()
        };
        assert_eq!(slots(&[5], &[]), [0x80, 0x84, 0x88, 0x8c]);
        assert_eq!(slots(&[5, 0x8c], &[]), [0x80, 0x84, 0x88]);
        // The second slot holds the entry of another function.
        assert_eq!(slots(&[5], &[0, 0x30]), [0x80]);
    }

    #[test]
    fn the_bytes_of_slots_and_of_index_tables_are_covered_up_to_their_ends() {
        let data = SwitchData {
            slots: BTreeSet::from([16, 20].map(VirtualAddress::new)),
            unresolved_targets: BTreeSet::new(),
            index_tables: BTreeMap::from([(VirtualAddress::new(24), VirtualAddress::new(27))]),
        };
        for address in 0..40 {
            assert_eq!(
                data.covers(VirtualAddress::new(address)),
                (16..27).contains(&address),
                "{address}"
            );
        }
        assert_eq!(
            data.end_of_part_at(VirtualAddress::new(17)),
            Some(VirtualAddress::new(20))
        );
    }
}
