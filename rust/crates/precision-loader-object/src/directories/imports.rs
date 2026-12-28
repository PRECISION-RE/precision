use object::LittleEndian as LE;
use object::pe::{IMAGE_DIRECTORY_ENTRY_IMPORT, ImageImportDescriptor, ImageNtHeaders32};
use object::read::pe::{Import, ImportTable};
use precision_binary_model::{AddressRange, VirtualAddress};
use precision_loader::{ImagePart, ImportKind, ImportedModule, ImportedSymbol, LoadError};
use precision_resource_bounds::ResourceBound;

use super::error::{DescriptorBeyondAddressSpace, SlotBeyondAddressSpace};
use crate::reader::{ADDRESS_WIDTH_BYTES, ImageReader, malformed};

/// Reads the modules the image imports from and the symbols it takes from each.
///
/// Descriptors end at a null descriptor.
/// Module and symbol counts are admitted as they grow.
/// Owned names and collection storage share the image's cumulative budget.
pub(crate) fn read_imports(reader: &ImageReader<'_>) -> Result<Vec<ImportedModule>, LoadError> {
    let part = ImagePart::Imports;
    let Some(directory) = reader.file().data_directory(IMAGE_DIRECTORY_ENTRY_IMPORT) else {
        return Ok(Vec::new());
    };
    let Some(table) = reader
        .file()
        .data_directories()
        .import_table(reader.input(), &reader.section_table())
        .map_err(malformed(part))?
    else {
        return Ok(Vec::new());
    };
    let mut modules = Vec::new();
    let mut symbol_count = 0_u64;
    let mut descriptors = table.descriptors().map_err(malformed(part))?;
    while let Some(descriptor) = descriptors.next().map_err(malformed(part))? {
        reader.checkpoint()?;
        reader
            .resources()
            .check(ResourceBound::EntryCount, modules.len() as u64 + 1)?;
        let name = table
            .name(descriptor.name.get(LE))
            .map_err(malformed(part))?;
        let name = reader.text(name)?;
        let first_thunk = descriptor.first_thunk.get(LE);
        let lookup = match descriptor.original_first_thunk.get(LE) {
            0 => first_thunk,
            original => original,
        };
        let symbols = read_symbols(reader, &table, lookup, first_thunk, &mut symbol_count)?;
        let range = descriptor_range(reader, directory.virtual_address.get(LE), modules.len())?;
        reader.push(
            &mut modules,
            ImportedModule::builder()
                .name(name)
                .symbols(symbols)
                .descriptor_range(range)
                .build(),
        )?;
    }
    Ok(modules)
}

fn descriptor_range(
    reader: &ImageReader<'_>,
    table_rva: u32,
    index: usize,
) -> Result<AddressRange<VirtualAddress>, LoadError> {
    let part = ImagePart::Imports;
    let relative = descriptor_relative_address(table_rva, index)?;
    AddressRange::builder()
        .start(reader.address_of(relative)?)
        .length(u64::try_from(size_of::<ImageImportDescriptor>()).map_err(malformed(part))?)
        .build()
        .map_err(malformed(part))
}

fn descriptor_relative_address(table_rva: u32, index: usize) -> Result<u32, LoadError> {
    let part = ImagePart::Imports;
    let width = u32::try_from(size_of::<ImageImportDescriptor>()).map_err(malformed(part))?;
    u32::try_from(index)
        .ok()
        .and_then(|index| width.checked_mul(index))
        .and_then(|offset| table_rva.checked_add(offset))
        .ok_or_else(|| LoadError::Malformed {
            part,
            source: Box::new(DescriptorBeyondAddressSpace { table_rva, index }),
        })
}

fn read_symbols(
    reader: &ImageReader<'_>,
    table: &ImportTable<'_>,
    lookup: u32,
    first_thunk: u32,
    symbol_count: &mut u64,
) -> Result<Vec<ImportedSymbol>, LoadError> {
    let part = ImagePart::Imports;
    let mut symbols = Vec::new();
    let mut thunks = table.thunks(lookup).map_err(malformed(part))?;
    let mut index = 0_u32;
    while let Some(thunk) = thunks.next::<ImageNtHeaders32>().map_err(malformed(part))? {
        reader.checkpoint()?;
        *symbol_count += 1;
        reader
            .resources()
            .check(ResourceBound::EntryCount, *symbol_count)?;
        let kind = match table
            .import::<ImageNtHeaders32>(thunk)
            .map_err(malformed(part))?
        {
            Import::Ordinal(ordinal) => ImportKind::ByOrdinal(ordinal),
            Import::Name(hint, name) => ImportKind::ByName {
                hint,
                name: reader.text(name)?,
            },
        };
        let slot = u32::try_from(ADDRESS_WIDTH_BYTES)
            .ok()
            .and_then(|width| width.checked_mul(index))
            .and_then(|offset| first_thunk.checked_add(offset))
            .ok_or_else(|| LoadError::Malformed {
                part,
                source: Box::new(SlotBeyondAddressSpace { first_thunk, index }),
            })?;
        reader.push(
            &mut symbols,
            ImportedSymbol::builder()
                .kind(kind)
                .slot(reader.address_of(slot)?)
                .build(),
        )?;
        index += 1;
    }
    Ok(symbols)
}

#[cfg(test)]
mod tests {
    use super::{DescriptorBeyondAddressSpace, descriptor_relative_address};
    use precision_loader::{ImagePart, LoadError};

    #[test]
    fn descriptor_offset_overflow_retains_table_and_index_without_wrapping() {
        assert_eq!(descriptor_relative_address(0x2000, 0).unwrap(), 0x2000);
        assert_eq!(descriptor_relative_address(0x2000, 1).unwrap(), 0x2014);
        let error = descriptor_relative_address(0xffff_fff0, 1).unwrap_err();
        let LoadError::Malformed { part, source } = error else {
            panic!("typed import offset refusal expected")
        };
        assert_eq!(part, ImagePart::Imports);
        assert_eq!(
            source.downcast_ref::<DescriptorBeyondAddressSpace>(),
            Some(&DescriptorBeyondAddressSpace {
                table_rva: 0xffff_fff0,
                index: 1
            })
        );
    }
}
