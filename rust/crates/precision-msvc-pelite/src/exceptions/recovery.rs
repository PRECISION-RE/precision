use std::mem::offset_of;

use super::{constants::BBT_SHIFT, header::read_header, maps};
use crate::MsvcRecoveryError;
use crate::error::FuncInfoCount;
use crate::reader::{ImageReader, RecordSource, recover_name};
use pelite::pe32::image::{ESTypeList, FuncInfo};
use precision_binary_model::VirtualAddress;
use precision_cpp::{
    ExceptionCatch, ExceptionFunction, ExceptionSpecification, ExceptionTry, ExceptionUnwind,
    ExceptionVersion,
};
use precision_loader::{LoadedImage, Machine};
use precision_pass_host::PassBudget;

/// Recover one explicitly addressed absolute PE32 `FuncInfo` and its bounded maps.
///
/// No parent function boundary or executable handler address is inferred here.
///
/// # Errors
///
/// A machine other than I386 and malformed metadata are typed per-candidate refusals.
/// Spent bounds stop recovery.
pub fn recover_exception_function(
    image: &LoadedImage,
    bytes: &[u8],
    address: VirtualAddress,
    budget: &mut PassBudget<'_>,
) -> Result<ExceptionFunction, MsvcRecoveryError> {
    match image.machine() {
        Machine::I386 => {}
        Machine::Other(machine) => {
            return Err(precision_msvc::MsvcExceptionError::UnsupportedMachine { machine }.into());
        }
    }
    let reader = ImageReader::builder().image(image).bytes(bytes).build();
    budget.charge::<ExceptionFunction>(0)?;
    let (raw, version) = read_header(&reader, address)?;
    let states = maps::non_negative(
        i32::from_le(raw.max_state),
        FuncInfoCount::MaxState,
        address,
    )?;
    let unwind_map = u32::from_le(raw.unwind_map.into_raw());
    let try_map = u32::from_le(raw.try_block_map.into_raw());
    let unwind = unwind_entries(&reader, address, states, budget)?;
    let tries = try_entries(
        &reader,
        address,
        u32::from_le(raw.try_blocks),
        states,
        budget,
    )?;
    let specification = maps::pointer(u32::from_le(raw.es_type_list.into_raw()))
        .map(|descriptor| {
            budget.charge::<ExceptionSpecification>(0)?;
            let raw: ESTypeList = reader.read(descriptor)?;
            let type_array =
                VirtualAddress::new(u64::from(u32::from_le(raw.type_array.into_raw())));
            let records = maps::handlers(
                &reader,
                VirtualAddress::new(descriptor.get() + offset_of!(ESTypeList, type_array) as u64),
                maps::non_negative(
                    i32::from_le(raw.count),
                    FuncInfoCount::SpecificationTypes,
                    descriptor,
                )?,
                |field| maps::table_at(&reader, field),
                budget,
            )?;
            let types = records
                .iter()
                .map(|record| catch_of(&reader, record, budget))
                .collect::<Result<Vec<_>, _>>()?;
            Ok::<_, MsvcRecoveryError>(
                ExceptionSpecification::builder()
                    .descriptor(descriptor)
                    .type_array(type_array)
                    .types(types)
                    .build(),
            )
        })
        .transpose()?;
    Ok(ExceptionFunction::builder()
        .descriptor(address)
        .version(version)
        .bbt_flags(u32::from_le(raw.magic_number) >> BBT_SHIFT)
        .state_count(states)
        .maybe_unwind_map(maps::pointer(unwind_map))
        .unwind(unwind)
        .maybe_try_map(maps::pointer(try_map))
        .tries(tries)
        .ip_map_count(u32::from_le(raw.ip_map_entries))
        .maybe_ip_map(maps::pointer(u32::from_le(raw.ip_to_state_map.into_raw())))
        .maybe_specification(specification)
        .maybe_flags((version == ExceptionVersion::Vc8).then_some(i32::from_le(raw.eh_flags)))
        .build())
}

/// The unwind entries of the map at `unwind_map`, each with its action pointer read from the image.
fn unwind_entries(
    reader: &ImageReader<'_>,
    header: VirtualAddress,
    states: u32,
    budget: &mut PassBudget<'_>,
) -> Result<Vec<ExceptionUnwind>, MsvcRecoveryError> {
    let records = if states == 0 {
        Vec::new()
    } else {
        let map = maps::table_at(
            reader,
            maps::field_at(header, offset_of!(FuncInfo, unwind_map)),
        )?;
        maps::unwind(reader, map, states, budget)?
    };
    records
        .into_iter()
        .map(|record| {
            budget.charge::<ExceptionUnwind>(0)?;
            Ok(ExceptionUnwind::builder()
                .descriptor(record.descriptor)
                .state(record.state)
                .to_state(record.to_state)
                .maybe_action(maps::pointer(reader.word(record.action_field)?))
                .build())
        })
        .collect()
}

/// The try entries of the map at `try_map`, each with its catch handlers recovered through their type names.
fn try_entries(
    reader: &ImageReader<'_>,
    header: VirtualAddress,
    try_blocks: u32,
    states: u32,
    budget: &mut PassBudget<'_>,
) -> Result<Vec<ExceptionTry>, MsvcRecoveryError> {
    let records = if try_blocks == 0 {
        Vec::new()
    } else {
        let map = maps::table_at(
            reader,
            maps::field_at(header, offset_of!(FuncInfo, try_block_map)),
        )?;
        maps::tries(reader, map, try_blocks, states, budget)?
    };
    records
        .into_iter()
        .map(|record| {
            budget.charge::<ExceptionTry>(0)?;
            let handler_array =
                VirtualAddress::new(u64::from(reader.word(record.handler_array_field)?));
            let handlers = maps::handlers(
                reader,
                record.handler_array_field,
                record.catch_count,
                |field| maps::table_at(reader, field),
                budget,
            )?;
            let catches = handlers
                .iter()
                .map(|handler| catch_of(reader, handler, budget))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(ExceptionTry::builder()
                .descriptor(record.descriptor)
                .low(record.low)
                .high(record.high)
                .catch_high(record.catch_high)
                .handler_array(handler_array)
                .catches(catches)
                .build())
        })
        .collect()
}

/// One catch handler with its decorated type name, read from the image.
fn catch_of(
    reader: &ImageReader<'_>,
    record: &super::HandlerRecord,
    budget: &mut PassBudget<'_>,
) -> Result<ExceptionCatch, MsvcRecoveryError> {
    budget.charge::<ExceptionCatch>(0)?;
    let type_descriptor = maps::pointer(reader.word(record.type_field)?);
    let decorated_name = type_descriptor
        .map(|address| recover_name(reader, address, budget))
        .transpose()?;
    Ok(ExceptionCatch::builder()
        .descriptor(record.descriptor)
        .adjectives(record.adjectives)
        .maybe_type_descriptor(type_descriptor)
        .maybe_decorated_name(decorated_name)
        .object_displacement(record.object_displacement)
        .maybe_handler(maps::pointer(reader.word(record.handler_field)?))
        .build())
}
