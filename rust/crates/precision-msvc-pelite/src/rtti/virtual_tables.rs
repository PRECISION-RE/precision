use precision_binary_model::VirtualAddress;
use precision_cpp::{RttiVirtualTable, VirtualTable, VirtualTableBoundary};
use precision_msvc::{MSVC_X86_POINTER_BYTES, recover_virtual_table};
use precision_pass_host::{PassBudget, PassStop};

use super::inventory::Inventory;
use crate::reader::ImageReader;

pub(super) fn recover_tables(
    reader: &ImageReader<'_>,
    inventory: &Inventory,
    budget: &mut PassBudget<'_>,
) -> Result<Vec<VirtualTable>, PassStop> {
    let mut tables = Vec::new();
    for (&prefix, &locator_address) in &inventory.slots {
        let Some(locator) = inventory.locators.get(&locator_address) else {
            continue;
        };
        let address =
            VirtualAddress::new(prefix.get().saturating_add(MSVC_X86_POINTER_BYTES as u64));
        let boundary_at = |slot| {
            inventory
                .slots
                .contains_key(&slot)
                .then_some(VirtualTableBoundary::FollowingLocator { slot })
        };
        let Some(mut table) =
            recover_virtual_table(reader.image, reader.bytes, address, boundary_at, budget)?
        else {
            continue;
        };
        table.rtti = Some(
            RttiVirtualTable::builder()
                .locator(locator_address)
                .type_descriptor(VirtualAddress::new(u64::from(u32::from_le(
                    locator.type_descriptor.into_raw(),
                ))))
                .object_offset(u32::from_le(locator.offset))
                .construction_displacement(u32::from_le(locator.cd_offset))
                .build(),
        );
        tables.push(table);
    }
    Ok(tables)
}
