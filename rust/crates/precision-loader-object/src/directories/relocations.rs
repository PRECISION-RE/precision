use object::pe::{
    BaseRelocationType, IMAGE_DIRECTORY_ENTRY_BASERELOC, IMAGE_REL_BASED_ABSOLUTE,
    IMAGE_REL_BASED_DIR64, IMAGE_REL_BASED_HIGH, IMAGE_REL_BASED_HIGHLOW, IMAGE_REL_BASED_LOW,
    ImageBaseRelocation,
};
use object::pod;
use object::{LittleEndian as LE, U16};
use precision_loader::{ImagePart, LoadError, Relocation, RelocationKind};
use precision_resource_bounds::ResourceBound;

use super::error::RelocationBlockError;
use crate::reader::{ImageReader, malformed};

/// A PE relocation word stores the in-page displacement below the four type bits.
const PAGE_OFFSET_BITS: u32 = 12;
const PAGE_OFFSET_MASK: u16 = (1 << PAGE_OFFSET_BITS) - 1;

/// Reads the base relocations of the image, block after block.
///
/// An absolute entry pads its block and is not a relocation.
/// Relocation count and collection storage are admitted as they grow.
pub(crate) fn read_relocations(reader: &ImageReader<'_>) -> Result<Vec<Relocation>, LoadError> {
    let part = ImagePart::Relocations;
    let Some(directory) = reader
        .file()
        .data_directory(IMAGE_DIRECTORY_ENTRY_BASERELOC)
    else {
        return Ok(Vec::new());
    };
    let mut remaining = directory
        .data(reader.input(), &reader.section_table())
        .map_err(malformed(part))?;
    let mut relocations = Vec::new();
    while !remaining.is_empty() {
        reader.checkpoint()?;
        let (page, entries) = take_block(&mut remaining).map_err(malformed(part))?;
        for entry in entries {
            reader.checkpoint()?;
            let word = entry.get(LE);
            let kind = BaseRelocationType(word >> PAGE_OFFSET_BITS);
            if kind == IMAGE_REL_BASED_ABSOLUTE {
                continue;
            }
            let offset = word & PAGE_OFFSET_MASK;
            let relative = page.checked_add(u32::from(offset)).ok_or_else(|| {
                malformed(part)(RelocationBlockError::AddressOverflow { page, offset })
            })?;
            reader
                .resources()
                .check(ResourceBound::EntryCount, relocations.len() as u64 + 1)?;
            reader.push(
                &mut relocations,
                Relocation::builder()
                    .address(reader.address_of(relative)?)
                    .kind(kind_of(kind))
                    .build(),
            )?;
        }
    }
    Ok(relocations)
}

/// Some linkers emit an odd number of complete words without a padding word.
/// The declared byte count still locates the next header exactly. Rounding it up would
/// discard two bytes of the next page. Keep the directory borrowed and never repair the image.
fn take_block<'data>(
    input: &mut &'data [u8],
) -> Result<(u32, &'data [U16<LE>]), RelocationBlockError> {
    let (header, tail) = pod::from_bytes::<ImageBaseRelocation>(input).map_err(|()| {
        RelocationBlockError::Header {
            available: input.len(),
        }
    })?;
    let size = header.size_of_block.get(LE);
    let bytes = (size as usize)
        .checked_sub(size_of::<ImageBaseRelocation>())
        .filter(|&length| length != 0)
        .ok_or(RelocationBlockError::TooShort { size })?;
    let (payload, next) = tail
        .split_at_checked(bytes)
        .ok_or(RelocationBlockError::Truncated {
            size,
            available: input.len(),
        })?;
    let entries = pod::slice_from_all_bytes::<U16<LE>>(payload)
        .map_err(|()| RelocationBlockError::PartialWord { size })?;
    *input = next;
    Ok((header.virtual_address.get(LE), entries))
}

fn kind_of(typ: BaseRelocationType) -> RelocationKind {
    match typ {
        IMAGE_REL_BASED_HIGH => RelocationKind::High,
        IMAGE_REL_BASED_LOW => RelocationKind::Low,
        IMAGE_REL_BASED_HIGHLOW => RelocationKind::HighLow,
        IMAGE_REL_BASED_DIR64 => RelocationKind::Dir64,
        other => RelocationKind::Other(u8::try_from(other.0).unwrap_or(u8::MAX)),
    }
}
