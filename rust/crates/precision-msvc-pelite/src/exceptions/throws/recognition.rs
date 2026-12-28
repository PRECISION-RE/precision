use std::mem::offset_of;

use pelite::pe32::image::{CatchableType, FuncInfo, ThrowInfo};
use precision_binary_model::VirtualAddress;
use precision_pass_host::{PassBudget, PassStop};

use super::super::{header::reads_with_expected_types, maps};
use super::naming_runs::NamingRuns;
use crate::reader::{ImageReader, RecordSource, has_type_code_name};

/// A `_ThrowInfo` found by its structure, with the entry count of its `CatchableTypeArray`.
pub(super) struct Recognized {
    pub(super) record: ThrowInfo,
    pub(super) array: VirtualAddress,
    pub(super) declared: u32,
}

/// What the words of a `_ThrowInfo` prove by themselves.
pub(super) enum Recognition {
    /// The first entry of the array, the thrown type, names a type, and the array fits its section: a record.
    Named(Recognized),
    /// The first entry names a type, and the array does not fit its section: the code has to push the record.
    Oversized(Recognized),
    /// The first entry names no type, and the array fits its section: the code has to push the record,
    /// and every other entry has to name a type.
    Unnamed(Recognized),
}

/// The `_ThrowInfo` that the words at `address` can be.
///
/// Both code pointers are null or name file-backed executable bytes.
/// No entry but the first is read, so words that are no record cost nothing of the run.
pub(super) fn recognize(reader: &ImageReader<'_>, address: VirtualAddress) -> Option<Recognition> {
    let candidate = candidate(reader, address)?;
    if is_func_info_tail(reader, address) {
        return None;
    }
    let fits = array_fits(reader, &candidate);
    // The entries follow the count word.
    if names_a_type(reader, maps::field_at(candidate.array, size_of::<u32>())) {
        return Some(if fits {
            Recognition::Named(candidate)
        } else {
            Recognition::Oversized(candidate)
        });
    }
    fits.then_some(Recognition::Unnamed(candidate))
}

/// Whether every entry of the array of `recognized` after the first names a type, one at the least.
///
/// The array fits its section, so every slot is file-backed.
///
/// # Errors
/// A spent pass deadline or resource bound.
pub(super) fn every_other_entry_names_a_type(
    reader: &ImageReader<'_>,
    recognized: &Recognized,
    runs: &mut NamingRuns,
    budget: &mut PassBudget<'_>,
) -> Result<bool, PassStop> {
    if recognized.declared < 2 {
        return Ok(false);
    }
    let slot_bytes = size_of::<u32>() as u64;
    let array = recognized.array.get();
    // The count word and the first entry precede the other entries.
    let second = array + 2 * slot_bytes;
    let end = runs.end(
        second,
        |slot| names_a_type(reader, VirtualAddress::new(slot)),
        budget,
    )?;
    Ok(end >= array + (u64::from(recognized.declared) + 1) * slot_bytes)
}

/// The words at `address` that have the shape of a `_ThrowInfo` over an array with a positive count.
fn candidate(reader: &ImageReader<'_>, address: VirtualAddress) -> Option<Recognized> {
    let record: ThrowInfo = reader.read(address).ok()?;
    let array = maps::pointer(u32::from_le(record.catchable_type_array.into_raw()))?;
    let code_or_null = |value: u32| {
        maps::pointer(value).is_none_or(|target| {
            reader
                .image
                .executable_bytes_at(reader.bytes, target)
                .is_some()
        })
    };
    if !code_or_null(u32::from_le(record.unwind.into_raw()))
        || !code_or_null(u32::from_le(record.forward_compat.into_raw()))
    {
        return None;
    }
    let declared = u32::try_from(reader.word(array).ok()?.cast_signed())
        .ok()
        .filter(|&count| count > 0)?;
    Some(Recognized {
        record,
        array,
        declared,
    })
}

/// Whether the array entry at `entry` names a catchable type whose type carries a decorated name.
fn names_a_type(reader: &ImageReader<'_>, entry: VirtualAddress) -> bool {
    let Some(catchable) = reader.word(entry).ok().and_then(maps::pointer) else {
        return false;
    };
    let Ok(catchable) = reader.read::<CatchableType>(catchable) else {
        return false;
    };
    maps::pointer(u32::from_le(catchable.type_descriptor.into_raw()))
        .is_some_and(|descriptor| has_type_code_name(reader, descriptor))
}

/// Whether the count word and every declared entry of the array lie in the file-backed bytes of its section.
fn array_fits(reader: &ImageReader<'_>, candidate: &Recognized) -> bool {
    let bytes = (u64::from(candidate.declared) + 1) * size_of::<u32>() as u64;
    usize::try_from(bytes).is_ok_and(|length| reader.span(candidate.array, length).is_ok())
}

/// Whether the words at `address` are the tail of a `FuncInfo` that names an expected-type list.
///
/// From its try map pointer on, such a header reads as a `_ThrowInfo` whose array is the list.
fn is_func_info_tail(reader: &ImageReader<'_>, address: VirtualAddress) -> bool {
    let tail = offset_of!(FuncInfo, es_type_list) - offset_of!(ThrowInfo, catchable_type_array);
    address
        .get()
        .checked_sub(tail as u64)
        .is_some_and(|start| reads_with_expected_types(reader, VirtualAddress::new(start)))
}
