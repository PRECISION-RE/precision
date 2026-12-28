use std::collections::{BTreeMap, btree_map::Entry};

use pelite::pe32::image::CatchableType as ImageCatchableType;
use precision_binary_model::VirtualAddress;
use precision_cpp::{CatchableType, MemberDisplacement, ThrowInfo};
use precision_msvc::{MSVC_X86_POINTER_BYTES, MsvcMetadataDiagnostic, MsvcMetadataError};
use precision_pass_host::{PassBudget, PassStop};

use super::super::maps;
use super::recognition::Recognized;
use crate::MsvcRecoveryError;
use crate::reader::{ImageReader, RecordSource, recover_name};

/// The structures already read, so that what several records share is read once.
#[derive(Default)]
pub(super) struct ReadStructures {
    /// Readable catchable types of each `CatchableTypeArray` read, by the address of the array.
    arrays: BTreeMap<VirtualAddress, Vec<CatchableType>>,
    /// Catchable types read, by address; a refused one holds nothing.
    types: BTreeMap<VirtualAddress, Option<CatchableType>>,
    /// Refusals, by the address of the refused structure.
    pub(super) refused: BTreeMap<VirtualAddress, MsvcMetadataDiagnostic>,
}

/// The record at `descriptor` with the readable catchable types of its array.
///
/// A refused catchable type is added to the refusals under its own address.
///
/// # Errors
/// A refused `CatchableTypeArray` refuses this record; spent bounds stop recovery.
pub(super) fn recover_throw_info(
    reader: &ImageReader<'_>,
    descriptor: VirtualAddress,
    recognized: &Recognized,
    read: &mut ReadStructures,
    budget: &mut PassBudget<'_>,
) -> Result<ThrowInfo, MsvcRecoveryError> {
    let shared = match read.arrays.entry(recognized.array) {
        Entry::Occupied(known) => known.into_mut(),
        Entry::Vacant(unread) => unread.insert(read_array(
            reader,
            recognized,
            &mut read.types,
            &mut read.refused,
            budget,
        )?),
    };
    // Each record holds its own copy of the types of its array, which is memory and no further entry.
    for catchable in shared.iter() {
        budget.charge_storage::<CatchableType>(catchable.decorated_name.as_str().len())?;
    }
    let catchable_types = shared.clone();
    budget.charge::<ThrowInfo>(0)?;
    let record = &recognized.record;
    Ok(ThrowInfo::builder()
        .descriptor(descriptor)
        .attributes(u32::from_le(record.attributes))
        .maybe_destructor(maps::pointer(u32::from_le(record.unwind.into_raw())))
        .maybe_forward_compat(maps::pointer(u32::from_le(
            record.forward_compat.into_raw(),
        )))
        .catchable_type_array(recognized.array)
        .declared_catchable_types(recognized.declared)
        .catchable_types(catchable_types)
        .build())
}

/// Keeps the first refusal of the structure at `address`.
pub(super) fn refuse(
    refused: &mut BTreeMap<VirtualAddress, MsvcMetadataDiagnostic>,
    address: VirtualAddress,
    cause: MsvcMetadataError,
    budget: &mut PassBudget<'_>,
) -> Result<(), PassStop> {
    if refused.contains_key(&address) {
        return Ok(());
    }
    budget.charge::<MsvcMetadataDiagnostic>(0)?;
    refused.insert(
        address,
        MsvcMetadataDiagnostic::builder()
            .address(address)
            .cause(cause)
            .build(),
    );
    Ok(())
}

/// The readable catchable types of the array that `recognized` names, in its order.
///
/// Each entry is charged before it is read, and a catchable type already read is not read again.
fn read_array(
    reader: &ImageReader<'_>,
    recognized: &Recognized,
    types: &mut BTreeMap<VirtualAddress, Option<CatchableType>>,
    refused: &mut BTreeMap<VirtualAddress, MsvcMetadataDiagnostic>,
    budget: &mut PassBudget<'_>,
) -> Result<Vec<CatchableType>, MsvcRecoveryError> {
    let entries = reader.array_bytes::<u32>(
        maps::field_at(recognized.array, size_of::<u32>()),
        recognized.declared,
        budget,
    )?;
    let mut readable = Vec::new();
    for encoded in entries.as_chunks::<MSVC_X86_POINTER_BYTES>().0 {
        budget.charge::<CatchableType>(0)?;
        let address = VirtualAddress::new(u64::from(u32::from_le_bytes(*encoded)));
        let known = match types.entry(address) {
            Entry::Occupied(known) => known.into_mut(),
            Entry::Vacant(unread) => unread.insert(match catchable_type(reader, address, budget) {
                Ok(recovered) => Some(recovered),
                Err(MsvcRecoveryError::Metadata(cause)) => {
                    refuse(refused, address, cause, budget)?;
                    None
                }
                Err(MsvcRecoveryError::Stop(stop)) => return Err(stop.into()),
            }),
        };
        if let Some(catchable) = known {
            budget.charge_payload(catchable.decorated_name.as_str().len())?;
            readable.push(catchable.clone());
        }
    }
    Ok(readable)
}

/// The `CatchableType` at `address` with the decorated name of its type descriptor.
fn catchable_type(
    reader: &ImageReader<'_>,
    address: VirtualAddress,
    budget: &mut PassBudget<'_>,
) -> Result<CatchableType, MsvcRecoveryError> {
    let raw: ImageCatchableType = reader.read(address)?;
    let type_descriptor =
        VirtualAddress::new(u64::from(u32::from_le(raw.type_descriptor.into_raw())));
    let decorated_name = recover_name(reader, type_descriptor, budget)?;
    Ok(CatchableType::builder()
        .descriptor(address)
        .properties(u32::from_le(raw.properties))
        .type_descriptor(type_descriptor)
        .decorated_name(decorated_name)
        .displacement(
            MemberDisplacement::builder()
                .member_offset(i32::from_le(raw.pmd.mdisp))
                .vbtable_pointer_offset(i32::from_le(raw.pmd.pdisp))
                .vbtable_entry_offset(i32::from_le(raw.pmd.vdisp))
                .build(),
        )
        .size_or_offset(i32::from_le(raw.size_or_offset))
        .maybe_copy_function(maps::pointer(u32::from_le(raw.copy_function.into_raw())))
        .build())
}
