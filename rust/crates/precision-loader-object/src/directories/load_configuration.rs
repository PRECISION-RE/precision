use object::LittleEndian as LE;
use object::pe::IMAGE_DIRECTORY_ENTRY_LOAD_CONFIG;
use precision_binary_model::{RelativeVirtualAddress, VirtualAddress};
use precision_loader::{
    ImagePart, LoadConfiguration, LoadConfigurationField, LoadConfigurationValue, LoadError,
    SafeSehTable,
};
use precision_resource_bounds::ResourceBound;

use crate::reader::{ADDRESS_WIDTH_BYTES, ImageReader, LOAD_CONFIGURATION_SIZE_FIELD_BYTES};

/// Reads the load configuration directory, `None` for an image without one.
///
/// The declared size determines which fields are present.
/// Fields beyond that size remain absent.
/// The size is admitted before reading; a size beyond the backed section is a truncation.
pub(crate) fn read_load_configuration(
    reader: &ImageReader<'_>,
) -> Result<Option<LoadConfiguration>, LoadError> {
    let part = ImagePart::LoadConfiguration;
    let Some(entry) = reader
        .file()
        .data_directory(IMAGE_DIRECTORY_ENTRY_LOAD_CONFIG)
    else {
        return Ok(None);
    };
    let relative = entry.virtual_address.get(LE);
    if relative == 0 {
        return Ok(None);
    }
    let data = reader.data_at(part, relative)?;
    let offset = reader.file_offset_of(relative).unwrap_or_default();
    let declared_size = data
        .first_chunk::<LOAD_CONFIGURATION_SIZE_FIELD_BYTES>()
        .map(|bytes| u32::from_le_bytes(*bytes))
        .ok_or(LoadError::Truncated {
            part,
            offset,
            length: LOAD_CONFIGURATION_SIZE_FIELD_BYTES as u64,
        })?;
    reader.resources().check(
        ResourceBound::DeclaredStructureSize,
        u64::from(declared_size),
    )?;
    let directory = data
        .get(..usize::try_from(declared_size).unwrap_or(usize::MAX))
        .ok_or(LoadError::Truncated {
            part,
            offset,
            length: u64::from(declared_size),
        })?;

    let mut values = Vec::new();
    for field in LoadConfigurationField::in_directory_order() {
        let start = field.offset() as usize;
        let end = start + field.width() as usize;
        let Some(bytes) = directory.get(start..end) else {
            break;
        };
        reader.push(
            &mut values,
            LoadConfigurationValue::builder()
                .field(field)
                .value(little_endian(bytes))
                .build(),
        )?;
    }
    let table = field_value(&values, LoadConfigurationField::SeHandlerTable);
    let count = field_value(&values, LoadConfigurationField::SeHandlerCount);
    let safe_seh_table = match (table, count) {
        (Some(table), Some(count)) if table != 0 && count != 0 => {
            Some(read_safe_seh_table(reader, table, count)?)
        }
        _ => None,
    };
    reader.charge_payload(size_of::<LoadConfiguration>())?;
    Ok(Some(
        LoadConfiguration::builder()
            .declared_size(declared_size)
            .values(values)
            .maybe_safe_seh_table(safe_seh_table)
            .build(),
    ))
}

/// Reads the `count` handlers of the table at `table`, 32-bit relative addresses.
fn read_safe_seh_table(
    reader: &ImageReader<'_>,
    table: u32,
    count: u32,
) -> Result<SafeSehTable, LoadError> {
    let part = ImagePart::SafeSehTable;
    reader
        .resources()
        .check(ResourceBound::EntryCount, u64::from(count))?;
    let relative = reader.relative_of(part, table)?;
    let data = reader.data_at(part, relative)?;
    let length = u64::from(count) * ADDRESS_WIDTH_BYTES as u64;
    let bytes = usize::try_from(length)
        .ok()
        .and_then(|length| data.get(..length))
        .ok_or(LoadError::Truncated {
            part,
            offset: reader.file_offset_of(relative).unwrap_or_default(),
            length,
        })?;
    let mut handlers = Vec::new();
    reader.reserve(&mut handlers, count as usize)?;
    for chunk in bytes.as_chunks::<ADDRESS_WIDTH_BYTES>().0 {
        reader.push(
            &mut handlers,
            RelativeVirtualAddress::new(u32::from_le_bytes(*chunk)),
        )?;
    }
    Ok(SafeSehTable::builder()
        .address(VirtualAddress::new(u64::from(table)))
        .handlers(handlers)
        .build())
}

/// The value of `field` among `values`.
fn field_value(values: &[LoadConfigurationValue], field: LoadConfigurationField) -> Option<u32> {
    values
        .iter()
        .find(|value| value.field() == field)
        .map(|value| value.value())
}

/// The unsigned value `bytes` spell in little-endian order, `bytes` being at most four.
fn little_endian(bytes: &[u8]) -> u32 {
    bytes
        .iter()
        .rev()
        .fold(0_u32, |value, byte| (value << u8::BITS) | u32::from(*byte))
}
