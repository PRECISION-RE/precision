use pelite::pe32::image::RTTICompleteObjectLocator;
use precision_binary_model::VirtualAddress;
use precision_loader::{LoadedImage, Machine};
use precision_msvc::MSVC_X86_POINTER_BYTES;
use precision_pass_host::{PassBudget, PassStop};

use super::{
    MsvcMetadataDiagnostic, MsvcMetadataRecovery, hierarchy::recover_hierarchy,
    inventory::Inventory, virtual_tables::recover_tables,
};
use crate::MsvcRecoveryError;
use crate::reader::{ImageReader, RecordSource, aligned_words};

/// Recover PE32 absolute RTTI hierarchies and candidate virtual method pointer runs.
///
/// # Errors
///
/// A spent pass deadline or resource bound; malformed candidates become diagnostics.
pub fn recover_rtti(
    image: &LoadedImage,
    bytes: &[u8],
    budget: &mut PassBudget<'_>,
) -> Result<MsvcMetadataRecovery, PassStop> {
    if image.machine() != Machine::I386 {
        return Ok(MsvcMetadataRecovery::default());
    }
    let reader = ImageReader::builder().image(image).bytes(bytes).build();
    let inventory = discover(&reader, budget)?;
    let virtual_tables = recover_tables(&reader, &inventory, budget)?;
    Ok(MsvcMetadataRecovery::builder()
        .classes(inventory.classes.into_values().collect())
        .virtual_tables(virtual_tables)
        .diagnostics(inventory.diagnostics.into_values().collect())
        .build())
}

fn discover(reader: &ImageReader<'_>, budget: &mut PassBudget<'_>) -> Result<Inventory, PassStop> {
    let mut inventory = Inventory::default();
    for (slot, pointer) in aligned_words(reader) {
        budget.checkpoint()?;
        let locator_address = VirtualAddress::new(u64::from(pointer));
        let method_slot =
            VirtualAddress::new(slot.get().saturating_add(MSVC_X86_POINTER_BYTES as u64));
        // A virtual table follows its locator pointer with its first method.
        let has_method = reader.word(method_slot).is_ok_and(|target| {
            reader
                .image
                .executable_bytes_at(reader.bytes, VirtualAddress::new(u64::from(target)))
                .is_some()
        });
        if inventory.locators.contains_key(&locator_address) {
            if has_method {
                budget.charge::<VirtualAddress>(0)?;
                inventory.slots.insert(slot, locator_address);
            }
            continue;
        }
        if inventory.diagnostics.contains_key(&locator_address) {
            continue;
        }
        let Ok(locator) = reader.read::<RTTICompleteObjectLocator>(locator_address) else {
            continue;
        };
        // With no method after the pointer, only a target with the locator signature declares a class.
        if !has_method && u32::from_le(locator.signature) != 0 {
            continue;
        }
        let type_descriptor =
            VirtualAddress::new(u64::from(u32::from_le(locator.type_descriptor.into_raw())));
        if !crate::reader::has_class_name(reader, type_descriptor) {
            continue;
        }
        match recover_hierarchy(reader, &locator, budget) {
            Ok(class) => {
                inventory
                    .classes
                    .entry((class.type_descriptor, class.hierarchy))
                    .or_insert(class);
                budget.charge::<RTTICompleteObjectLocator>(0)?;
                inventory.locators.insert(locator_address, locator);
                if has_method {
                    budget.charge::<VirtualAddress>(0)?;
                    inventory.slots.insert(slot, locator_address);
                }
            }
            Err(MsvcRecoveryError::Metadata(cause)) => {
                budget.charge::<MsvcMetadataDiagnostic>(0)?;
                inventory.diagnostics.insert(
                    locator_address,
                    MsvcMetadataDiagnostic::builder()
                        .address(locator_address)
                        .cause(cause)
                        .build(),
                );
            }
            Err(MsvcRecoveryError::Stop(stop)) => return Err(stop),
        }
    }
    Ok(inventory)
}
