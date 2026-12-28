use std::collections::BTreeMap;

use precision_binary_model::VirtualAddress;
use precision_cpp::ThrowInfo;
use precision_loader::{LoadedImage, Machine};
use precision_msvc::MsvcMetadataRecovery;
use precision_pass_host::{PassBudget, PassStop};

use super::naming_runs::NamingRuns;
use super::pushed::pushed_records;
use super::recognition::{Recognition, Recognized, every_other_entry_names_a_type, recognize};
use super::recovery::{ReadStructures, recover_throw_info, refuse};
use crate::MsvcRecoveryError;
use crate::reader::{ImageReader, aligned_words};

/// Recover the `_ThrowInfo` records of a PE32 image and the catchable types that each one declares.
///
/// A record is recognized where the first entry of its array names a type and the array fits its section.
/// Where the array does not fit, the code has to push the record, and the array is then refused by name.
/// Where the first entry names no type, the array has to fit, the code has to push the record, and every
/// other entry has to name a type.
/// A refused array or catchable type becomes a diagnostic, and the others are kept.
/// Each entry of a recognized record is charged before it is read, and a shared array is read once.
/// Only the throw records and the diagnostics of the returned recovery are filled.
///
/// # Errors
/// A spent pass deadline or resource bound.
pub fn recover_throw_information(
    image: &LoadedImage,
    bytes: &[u8],
    budget: &mut PassBudget<'_>,
) -> Result<MsvcMetadataRecovery, PassStop> {
    let mut recovery = MsvcMetadataRecovery::default();
    if image.machine() != Machine::I386 {
        return Ok(recovery);
    }
    let reader = ImageReader::builder().image(image).bytes(bytes).build();
    let mut read = ReadStructures::default();
    let mut unproven = BTreeMap::new();
    for (address, _) in aligned_words(&reader) {
        budget.checkpoint()?;
        match recognize(&reader, address) {
            Some(Recognition::Named(recognized)) => {
                let records = &mut recovery.throw_infos;
                keep(&reader, address, &recognized, &mut read, records, budget)?;
            }
            Some(recognition) => {
                budget.charge_storage::<(VirtualAddress, Recognition)>(0)?;
                unproven.insert(address, recognition);
            }
            None => {}
        }
    }
    // Start-up code pushes the bounds of its initializer tables, whose words have the shape of a record.
    let mut runs = NamingRuns::default();
    for address in pushed_records(&reader, &unproven, budget)? {
        let recognized = match unproven.get(&address) {
            Some(Recognition::Oversized(recognized)) => recognized,
            Some(Recognition::Unnamed(recognized))
                if every_other_entry_names_a_type(&reader, recognized, &mut runs, budget)? =>
            {
                recognized
            }
            _ => continue,
        };
        let records = &mut recovery.throw_infos;
        keep(&reader, address, recognized, &mut read, records, budget)?;
    }
    recovery.throw_infos.sort_by_key(|record| record.descriptor);
    recovery.diagnostics = read.refused.into_values().collect();
    Ok(recovery)
}

/// Adds the record at `address` to `records`, or its refusal to those of `read`.
fn keep(
    reader: &ImageReader<'_>,
    address: VirtualAddress,
    recognized: &Recognized,
    read: &mut ReadStructures,
    records: &mut Vec<ThrowInfo>,
    budget: &mut PassBudget<'_>,
) -> Result<(), PassStop> {
    match recover_throw_info(reader, address, recognized, read, budget) {
        Ok(record) => records.push(record),
        Err(MsvcRecoveryError::Metadata(cause)) => {
            refuse(&mut read.refused, address, cause, budget)?;
        }
        Err(MsvcRecoveryError::Stop(stop)) => return Err(stop),
    }
    Ok(())
}
