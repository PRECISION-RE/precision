use std::collections::{BTreeMap, BTreeSet};

use precision_binary_model::VirtualAddress;
use precision_cpp::{
    ObjectVirtualPointerWrite, RttiVirtualTable, VirtualMethodSlot, VirtualPointerWriteOrigin,
    VirtualTable, VirtualTableBoundary,
};
use precision_decoder::{DecodedInstruction, Decoder, MemoryImmediateStore};
use precision_loader::{LoadedImage, Machine};
use precision_msvc::{MSVC_X86_POINTER_BYTES, recover_virtual_table};
use precision_pass_host::{PassBudget, PassStop};

use super::discovery::{
    instruction_coverage,
    recovered_code::RecoveredCode,
    routines::{BoundaryStrength, RoutineMemory},
};
use crate::JumpTable;

pub(super) fn recover(
    image: &LoadedImage,
    bytes: &[u8],
    decoder: &dyn Decoder,
    known: Vec<VirtualTable>,
    budget: &mut PassBudget<'_>,
) -> Result<Vec<VirtualTable>, PassStop> {
    if image.machine() != Machine::I386 {
        return Ok(known);
    }
    let mut stores = collect_stores(image, bytes, decoder, budget)?;
    if stores.is_empty() {
        return Ok(known);
    }
    let mut rtti_by_table = BTreeMap::new();
    let mut prefixes = BTreeSet::new();
    for table in known {
        if table.rtti.is_some() {
            let prefix = VirtualAddress::new(
                table
                    .address
                    .get()
                    .saturating_sub(MSVC_X86_POINTER_BYTES as u64),
            );
            budget.charge::<VirtualAddress>(0)?;
            prefixes.insert(prefix);
        }
        budget.charge::<(VirtualAddress, Option<RttiVirtualTable>)>(0)?;
        rtti_by_table.insert(table.address, table.rtti);
    }
    for &address in stores.keys() {
        if let std::collections::btree_map::Entry::Vacant(entry) = rtti_by_table.entry(address) {
            budget.charge::<(VirtualAddress, Option<RttiVirtualTable>)>(0)?;
            entry.insert(None);
        }
    }
    let mut recovered = Vec::new();
    for (&address, &rtti) in &rtti_by_table {
        let boundary_at = |slot| {
            if prefixes.contains(&slot) {
                Some(VirtualTableBoundary::FollowingLocator { slot })
            } else if slot != address && rtti_by_table.contains_key(&slot) {
                Some(VirtualTableBoundary::FollowingTable { slot })
            } else {
                None
            }
        };
        let Some(mut table) = recover_virtual_table(image, bytes, address, boundary_at, budget)?
        else {
            continue;
        };
        table.rtti = rtti;
        table.object_writes = stores.remove(&address).unwrap_or_default();
        recovered.push(table);
    }
    Ok(recovered)
}

fn collect_stores(
    image: &LoadedImage,
    bytes: &[u8],
    decoder: &dyn Decoder,
    budget: &mut PassBudget<'_>,
) -> Result<BTreeMap<VirtualAddress, Vec<ObjectVirtualPointerWrite>>, PassStop> {
    let mut stores = BTreeMap::<VirtualAddress, Vec<ObjectVirtualPointerWrite>>::new();
    for section in image
        .sections()
        .iter()
        .filter(|section| section.permissions().executable())
    {
        let backing = image.section_bytes(bytes, section);
        for offset in 0..backing.len() {
            budget.checkpoint()?;
            let instruction = VirtualAddress::new(
                section
                    .runtime_range()
                    .start()
                    .get()
                    .saturating_add(offset as u64),
            );
            let Some(store) = decoder
                .decode_typed(backing.get(offset..).unwrap_or_default(), instruction)
                .ok()
                .and_then(|typed| typed.memory_immediate_store())
            else {
                continue;
            };
            let address = VirtualAddress::new(u64::from(store.value));
            let Some(pointer) = image
                .mapped_bytes_at(bytes, address)
                .and_then(<[u8]>::first_chunk::<MSVC_X86_POINTER_BYTES>)
                .map(|encoded| VirtualAddress::new(u64::from(u32::from_le_bytes(*encoded))))
            else {
                continue;
            };
            if image.executable_bytes_at(bytes, pointer).is_none() {
                continue;
            }
            let write = object_write(instruction, store, VirtualPointerWriteOrigin::ByteScan);
            if stores
                .get(&address)
                .is_some_and(|writes| writes.contains(&write))
            {
                continue;
            }
            if !stores.contains_key(&address) {
                budget.charge::<Vec<ObjectVirtualPointerWrite>>(0)?;
            }
            budget.charge::<ObjectVirtualPointerWrite>(0)?;
            stores.entry(address).or_default().push(write);
        }
    }
    Ok(stores)
}

fn object_write(
    instruction: VirtualAddress,
    store: MemoryImmediateStore,
    origin: VirtualPointerWriteOrigin,
) -> ObjectVirtualPointerWrite {
    ObjectVirtualPointerWrite::builder()
        .instruction(instruction)
        .origin(origin)
        .base(store.base)
        .displacement(store.displacement)
        .build()
}

pub(super) fn observe<'a>(
    image: &LoadedImage,
    bytes: &[u8],
    instruction: VirtualAddress,
    decoded: &DecodedInstruction,
    tables: &'a mut Vec<VirtualTable>,
    budget: &mut PassBudget<'_>,
) -> Result<Option<&'a VirtualTable>, PassStop> {
    if image.machine() != Machine::I386 {
        return Ok(None);
    }
    let Some(store) = decoded.typed().memory_immediate_store() else {
        return Ok(None);
    };
    let address = VirtualAddress::new(u64::from(store.value));
    let write = object_write(instruction, store, VirtualPointerWriteOrigin::ByteScan);
    if let Some(table) = tables.iter_mut().find(|table| table.address == address) {
        if !table.object_writes.contains(&write) {
            budget.charge::<ObjectVirtualPointerWrite>(0)?;
            table.object_writes.push(write);
        }
        return Ok(None);
    }
    let boundary_at = |slot| {
        tables.iter().find_map(|table| {
            if table.address == slot {
                Some(VirtualTableBoundary::FollowingTable { slot })
            } else if table.rtti.is_some()
                && table
                    .address
                    .get()
                    .checked_sub(MSVC_X86_POINTER_BYTES as u64)
                    == Some(slot.get())
            {
                Some(VirtualTableBoundary::FollowingLocator { slot })
            } else {
                None
            }
        })
    };
    let Some(mut table) = recover_virtual_table(image, bytes, address, boundary_at, budget)? else {
        return Ok(None);
    };
    budget.charge::<ObjectVirtualPointerWrite>(0)?;
    table.object_writes.push(write);
    for previous in tables.iter_mut() {
        budget.checkpoint()?;
        if let Some(index) = previous
            .methods
            .iter()
            .position(|method| method.slot == address)
        {
            previous.methods.truncate(index);
            previous.boundary = VirtualTableBoundary::FollowingTable { slot: address };
        }
    }
    tables.push(table);
    Ok(tables.last())
}

/// Methods of `table` that are entries.
///
/// Run-time type information proves the table, and with it each method.
/// Without it, a run of code addresses can also hold inner blocks and numbers.
/// Each method is then judged on the code at its address, where a function must surely be able to start.
/// The other methods stay slots of the table, and the search for addresses in data judges them later.
pub(super) fn entries(
    table: &VirtualTable,
    code: &RecoveredCode<'_>,
    memory: &mut RoutineMemory,
    budget: &mut PassBudget<'_>,
) -> Result<Vec<VirtualMethodSlot>, PassStop> {
    let mut entries = Vec::new();
    for method in &table.methods {
        if table.rtti.is_some()
            || code.seeds.contains_key(&method.target)
            || code.boundary().strength(method.target) == Some(BoundaryStrength::Strong)
                && code
                    .routine()
                    .read_once(method.target, memory, budget)?
                    .is_some()
        {
            entries.push(*method);
        }
    }
    Ok(entries)
}

/// Drops the tables without run-time type information that lie on recovered code or on a switch table.
///
/// The bytes of a chain of `push 0`, or the slots of a switch, are executable addresses in a row too.
pub(super) fn retain_unclaimed(
    tables: &mut Vec<VirtualTable>,
    instructions: &BTreeMap<VirtualAddress, DecodedInstruction>,
    jump_tables: &[JumpTable],
) {
    let switch_slots: BTreeSet<_> = jump_tables
        .iter()
        .flat_map(|table| &table.entries)
        .map(|entry| entry.slot)
        .collect();
    tables.retain(|table| {
        table.rtti.is_some()
            || !switch_slots.contains(&table.address)
                && !instruction_coverage::overlaps(
                    instructions,
                    table.address,
                    MSVC_X86_POINTER_BYTES as u64,
                )
    });
}

pub(super) fn mark_rooted(
    tables: &mut [VirtualTable],
    instructions: &BTreeMap<VirtualAddress, DecodedInstruction>,
    budget: &PassBudget<'_>,
) -> Result<(), PassStop> {
    for table in tables {
        table.object_writes.sort_by_key(|write| write.instruction);
        for write in &mut table.object_writes {
            budget.checkpoint()?;
            if instructions
                .get(&write.instruction)
                .and_then(|instruction| instruction.typed().memory_immediate_store())
                .is_some_and(|store| {
                    u64::from(store.value) == table.address.get()
                        && store.base == write.base
                        && store.displacement == write.displacement
                })
            {
                write.origin = VirtualPointerWriteOrigin::ControlFlow;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_decoder_iced_x86::IcedDecoder;
    use precision_loader::Loader;
    use precision_loader_object::ObjectLoader;
    use precision_resource_bounds::ResourceBounds;

    #[test]
    fn store_scanning_itself_obeys_cumulative_bounds() {
        let bytes = precision_fixtures::msvc_object_tables_image();
        let image = ObjectLoader
            .load(&bytes, &ResourceBounds::default())
            .unwrap();
        for bounds in [
            ResourceBounds::builder().entry_count(1).build(),
            ResourceBounds::builder().pass_memory_bytes(0).build(),
            ResourceBounds::builder().pass_time_budget_ms(0).build(),
        ] {
            let context = precision_fixtures::checked_pass_context(
                &bounds,
                PassBudget::resource_declarations(),
            );
            assert!(
                recover(
                    &image,
                    &bytes,
                    &IcedDecoder,
                    Vec::new(),
                    &mut PassBudget::new(&context)
                )
                .is_err()
            );
        }
    }

    #[test]
    fn method_pointer_run_itself_obeys_cumulative_bounds() {
        let bytes = precision_fixtures::msvc_object_tables_image();
        let image = ObjectLoader
            .load(&bytes, &ResourceBounds::default())
            .unwrap();
        for bounds in [
            ResourceBounds::builder().entry_count(1).build(),
            ResourceBounds::builder().pass_memory_bytes(0).build(),
            ResourceBounds::builder().pass_time_budget_ms(0).build(),
        ] {
            let context = precision_fixtures::checked_pass_context(
                &bounds,
                PassBudget::resource_declarations(),
            );
            assert!(
                recover_virtual_table(
                    &image,
                    &bytes,
                    VirtualAddress::new(0x0040_2200),
                    |_| None,
                    &mut PassBudget::new(&context)
                )
                .is_err()
            );
        }
    }
}
