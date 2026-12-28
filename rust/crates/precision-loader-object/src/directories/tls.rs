use object::LittleEndian as LE;
use object::pe::{IMAGE_DIRECTORY_ENTRY_TLS, ImageTlsDirectory32};
use object::pod;
use precision_binary_model::VirtualAddress;
use precision_loader::{ImagePart, LoadError, TlsDirectory};
use precision_resource_bounds::ResourceBound;

use crate::reader::ImageReader;

/// Reads the thread local storage directory and the callbacks it lists, `None` for an image without directory.
///
/// Callbacks are 32-bit addresses ending at a zero entry.
/// Their count and overlapping temporary and output buffers share the image budget.
pub(crate) fn read_tls(reader: &ImageReader<'_>) -> Result<Option<TlsDirectory>, LoadError> {
    let part = ImagePart::Tls;
    let Some(entry) = reader.file().data_directory(IMAGE_DIRECTORY_ENTRY_TLS) else {
        return Ok(None);
    };
    let relative = entry.virtual_address.get(LE);
    if relative == 0 {
        return Ok(None);
    }
    let data = reader.data_at(part, relative)?;
    let (directory, _) =
        pod::from_bytes::<ImageTlsDirectory32>(data).map_err(|()| LoadError::Truncated {
            part,
            offset: reader.file_offset_of(relative).unwrap_or_default(),
            length: size_of::<ImageTlsDirectory32>() as u64,
        })?;
    let callbacks_address = directory.address_of_call_backs.get(LE);
    let callbacks = if callbacks_address == 0 {
        Vec::new()
    } else {
        let raw = reader.zero_terminated_list(
            part,
            reader.relative_of(part, callbacks_address)?,
            |count| Ok(reader.resources().check(ResourceBound::EntryCount, count)?),
        )?;
        let mut callbacks = Vec::new();
        reader.reserve(&mut callbacks, raw.len())?;
        for callback in raw {
            reader.push(&mut callbacks, VirtualAddress::new(u64::from(callback)))?;
        }
        callbacks
    };
    reader.charge_payload(size_of::<TlsDirectory>())?;
    Ok(Some(
        TlsDirectory::builder()
            .raw_data_start(VirtualAddress::new(u64::from(
                directory.start_address_of_raw_data.get(LE),
            )))
            .raw_data_end(VirtualAddress::new(u64::from(
                directory.end_address_of_raw_data.get(LE),
            )))
            .index_address(VirtualAddress::new(u64::from(
                directory.address_of_index.get(LE),
            )))
            .zero_fill_size(directory.size_of_zero_fill.get(LE))
            .characteristics(directory.characteristics.get(LE))
            .callbacks(callbacks)
            .build(),
    ))
}
