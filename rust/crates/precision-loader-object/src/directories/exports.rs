use object::LittleEndian as LE;
use object::read::pe::ExportTarget as LibraryTarget;
use precision_loader::{ExportTable, ExportTarget, ExportedSymbol, ImagePart, LoadError};
use precision_resource_bounds::ResourceBound;
use std::io::{Cursor, Write};

use super::error::ExportReadError;
use crate::reader::{EXPORT_ORDINAL_DECIMAL_BYTES, ImageReader, malformed};

/// Reads the symbols the image exports, `None` for an image without export table.
///
/// Address and name counts are admitted before collection.
/// Borrowed name indices preserve the last name associated with each ordinal.
pub(crate) fn read_exports(reader: &ImageReader<'_>) -> Result<Option<ExportTable>, LoadError> {
    let part = ImagePart::Exports;
    let Some(table) = reader
        .file()
        .data_directories()
        .export_table(reader.input(), &reader.section_table())
        .map_err(malformed(part))?
    else {
        return Ok(None);
    };
    reader
        .resources()
        .check(ResourceBound::EntryCount, table.addresses().len() as u64)?;
    let module_name = table
        .name_from_pointer(table.directory().name.get(LE))
        .map_err(malformed(part))?;
    let module_name = reader.text(module_name)?;
    reader.resources().check(
        ResourceBound::EntryCount,
        table.name_pointers().len() as u64,
    )?;
    let mut names = Vec::new();
    reader.reserve(&mut names, table.addresses().len())?;
    names.resize(table.addresses().len(), None);
    for (pointer, index) in table.name_iter() {
        reader.checkpoint()?;
        let name = table.name_from_pointer(pointer).map_err(malformed(part))?;
        reader.text_length(name)?;
        table.address_by_index(index).map_err(malformed(part))?;
        let addresses = names.len();
        let slot = names.get_mut(usize::from(index.0)).ok_or_else(|| {
            malformed(part)(ExportReadError::NameIndexOutside {
                index: index.0,
                addresses,
            })
        })?;
        *slot = Some(name);
    }
    let mut symbols = Vec::new();
    reader.reserve(&mut symbols, table.addresses().len())?;
    for ((_, ordinal, address), name) in table.address_iter().zip(names) {
        reader.checkpoint()?;
        let target = match table
            .target_from_address(address)
            .map_err(malformed(part))?
        {
            LibraryTarget::Address(relative) => ExportTarget::Address(reader.address_of(relative)?),
            LibraryTarget::ForwardByOrdinal(library, ordinal) => {
                let mut decimal = Cursor::new([0_u8; EXPORT_ORDINAL_DECIMAL_BYTES]);
                write!(decimal, "{}", ordinal.0).map_err(malformed(part))?;
                let length = usize::try_from(decimal.position()).map_err(malformed(part))?;
                let digits = decimal.get_ref().get(..length).ok_or_else(|| {
                    malformed(part)(ExportReadError::OrdinalBufferLength {
                        length,
                        capacity: EXPORT_ORDINAL_DECIMAL_BYTES,
                    })
                })?;
                ExportTarget::Forwarder(reader.join_text(&[library, b".#", digits])?)
            }
            LibraryTarget::ForwardByName(library, name) => {
                ExportTarget::Forwarder(reader.join_text(&[library, b".", name])?)
            }
        };
        reader.push(
            &mut symbols,
            ExportedSymbol::builder()
                .ordinal(u32::from(ordinal.0))
                .maybe_name(name.map(|name| reader.text(name)).transpose()?)
                .target(target)
                .build(),
        )?;
    }
    Ok(Some(
        ExportTable::builder()
            .module_name(module_name)
            .ordinal_base(u32::from(table.ordinal_base()))
            .symbols(symbols)
            .build(),
    ))
}
