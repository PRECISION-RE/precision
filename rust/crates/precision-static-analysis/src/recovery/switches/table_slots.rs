use std::collections::{BTreeMap, BTreeSet};

use precision_binary_model::VirtualAddress;
use precision_decoder::DecodedInstruction;
use precision_loader::LoadedImage;
use precision_pass_host::{PassBudget, PassStop};

use super::super::discovery::instruction_coverage;
use super::{constants::SLOT_BYTES, proven_index::ProvenIndex};
use crate::{IndexBound, JumpTableEntry};

/// Reads the slots a bounded index selects.
#[derive(Debug, Clone, Copy, bon::Builder)]
pub(super) struct TableSlots<'a> {
    image: &'a LoadedImage,
    bytes: &'a [u8],
    instructions: &'a BTreeMap<VirtualAddress, DecodedInstruction>,
    /// First slots of the tables that indexed jumps read.
    table_starts: &'a BTreeSet<VirtualAddress>,
}

impl TableSlots<'_> {
    /// Slots of `table` in index order, or nothing when it has none.
    ///
    /// A table ends before a slot that holds no address of code, and where the table of another jump starts.
    /// Behind a table of bytes, one such slot refuses the whole table, since its slots are in no order.
    /// A mask states no least index, and compilers skip the first slots by an odd table address.
    /// Under a mask, the first slots that lie on decoded instructions are therefore left out.
    pub(super) fn read(
        &self,
        table: VirtualAddress,
        proven: &ProvenIndex,
        budget: &mut PassBudget<'_>,
    ) -> Result<Option<Vec<JumpTableEntry>>, PassStop> {
        let Ok(count) = u32::try_from(proven.count) else {
            return Ok(None);
        };
        let positions = match proven.index_table {
            Some(index_table) => match self.index_bytes(index_table, count) {
                Some(positions) => Some(positions),
                None => return Ok(None),
            },
            None => None,
        };
        let mut entries = Vec::new();
        for index in 0..count {
            budget.checkpoint()?;
            let position = positions
                .and_then(|positions| positions.get(usize::try_from(index).ok()?))
                .map_or(index, |position| u32::from(*position));
            let Some(slot) = slot_address(table, position, proven.descending) else {
                return Ok(None);
            };
            if entries.is_empty()
                && matches!(proven.bound, IndexBound::Mask { .. })
                && instruction_coverage::overlaps(self.instructions, slot, SLOT_BYTES)
            {
                continue;
            }
            let starts_another = slot != table && self.table_starts.contains(&slot);
            let Some(target) = self.target(slot).filter(|_| !starts_another) else {
                if positions.is_some() {
                    return Ok(None);
                }
                break;
            };
            budget.charge::<JumpTableEntry>(0)?;
            entries.push(
                JumpTableEntry::builder()
                    .index(index)
                    .slot(slot)
                    .target(target)
                    .build(),
            );
        }
        Ok((!entries.is_empty()).then_some(entries))
    }

    fn index_bytes(&self, index_table: VirtualAddress, count: u32) -> Option<&[u8]> {
        self.image
            .mapped_bytes_at(self.bytes, index_table)?
            .get(..usize::try_from(count).ok()?)
    }

    /// The address of code that `slot` holds, when it lies in the image file.
    fn target(&self, slot: VirtualAddress) -> Option<VirtualAddress> {
        let encoded = self
            .image
            .mapped_bytes_at(self.bytes, slot)?
            .first_chunk()?;
        let target = VirtualAddress::new(u64::from(u32::from_le_bytes(*encoded)));
        self.image
            .executable_bytes_at(self.bytes, target)
            .map(|_| target)
    }
}

fn slot_address(table: VirtualAddress, position: u32, descending: bool) -> Option<VirtualAddress> {
    let distance = u64::from(position) * SLOT_BYTES;
    let slot = if descending {
        table.get().checked_sub(distance)?
    } else {
        table.get().checked_add(distance)?
    };
    Some(VirtualAddress::new(slot))
}
