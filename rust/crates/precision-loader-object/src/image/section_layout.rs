use object::LittleEndian as LE;
use object::pe::{
    IMAGE_SCN_MEM_EXECUTE, IMAGE_SCN_MEM_READ, IMAGE_SCN_MEM_WRITE, ImageSectionHeader,
};
use precision_binary_model::{
    AddressRange, FileOffset, MappedSegment, RelativeVirtualAddress, StageMapping, VirtualAddress,
};
use precision_loader::{ImagePart, LoadError, Section, SectionPermissions};

use crate::reader::ImageReader;

/// The sections of an image and the mapping of the bytes of its file onto the addresses of the loaded image.
#[derive(Debug)]
pub(crate) struct SectionLayout {
    pub(crate) sections: Vec<Section>,
    pub(crate) mapping: StageMapping,
}

/// Reads the table of sections and maps the headers and the data of each section.
///
/// A section covers the larger of its virtual size and raw size from its virtual address.
/// All backed raw data is mapped; missing raw data is a truncation.
/// Overlapping file or runtime ranges are refused.
pub(crate) fn read_sections(reader: &ImageReader<'_>) -> Result<SectionLayout, LoadError> {
    let table = reader.section_table();
    let image_base = VirtualAddress::new(u64::from(reader.image_base()));
    let input_length = reader.input().len() as u64;

    let headers_size = u64::from(
        reader
            .file()
            .nt_headers()
            .optional_header
            .size_of_headers
            .get(LE),
    );
    if headers_size > input_length {
        return Err(LoadError::Truncated {
            part: ImagePart::Headers,
            offset: 0,
            length: headers_size,
        });
    }
    let mut segments = Vec::new();
    if headers_size > 0 {
        reader.push(
            &mut segments,
            segment(FileOffset::new(0), image_base, headers_size)?,
        )?;
    }

    let mut sections = Vec::new();
    for header in table.iter() {
        reader.checkpoint()?;
        let (section, segment) = read_section(reader, header, image_base, input_length)?;
        reader.push(&mut sections, section)?;
        if let Some(segment) = segment {
            reader.push(&mut segments, segment)?;
        }
    }
    let sort_bytes = size_of_val(segments.as_slice());
    reader.charge_payload(sort_bytes)?;
    Ok(SectionLayout {
        sections,
        mapping: StageMapping::new(segments)?,
    })
}

/// The section of `header` and the segment that maps the data the file holds for it, if it holds any.
fn read_section(
    reader: &ImageReader<'_>,
    header: &ImageSectionHeader,
    image_base: VirtualAddress,
    input_length: u64,
) -> Result<(Section, Option<MappedSegment>), LoadError> {
    let virtual_size = header.virtual_size.get(LE);
    let raw_size = header.size_of_raw_data.get(LE);
    let runtime_length = u64::from(virtual_size.max(raw_size));
    let start = VirtualAddress::from_relative(
        image_base,
        RelativeVirtualAddress::new(header.virtual_address.get(LE)),
    )?;
    let file_length = u64::from(raw_size);
    let file_start = FileOffset::new(u64::from(header.pointer_to_raw_data.get(LE)));
    let (file_range, segment_of_data) = if file_length == 0 {
        (None, None)
    } else {
        if file_start.get().saturating_add(file_length) > input_length {
            return Err(LoadError::Truncated {
                part: ImagePart::SectionTable,
                offset: file_start.get(),
                length: file_length,
            });
        }
        (
            Some(
                AddressRange::builder()
                    .start(file_start)
                    .length(file_length)
                    .build()?,
            ),
            Some(segment(file_start, start, file_length)?),
        )
    };
    let flags = header.characteristics.get(LE).0;
    let section = Section::builder()
        .name(reader.section_name(&header.name)?)
        .runtime_range(
            AddressRange::builder()
                .start(start)
                .length(runtime_length)
                .build()?,
        )
        .maybe_file_range(file_range)
        .permissions(
            SectionPermissions::builder()
                .readable(flags & IMAGE_SCN_MEM_READ.0 != 0)
                .writable(flags & IMAGE_SCN_MEM_WRITE.0 != 0)
                .executable(flags & IMAGE_SCN_MEM_EXECUTE.0 != 0)
                .build(),
        )
        .build();
    Ok((section, segment_of_data))
}

/// The segment that maps `length` bytes of the file from `file_start` onto the addresses from `runtime_start`.
fn segment(
    file_start: FileOffset,
    runtime_start: VirtualAddress,
    length: u64,
) -> Result<MappedSegment, LoadError> {
    Ok(MappedSegment::builder()
        .file(
            AddressRange::builder()
                .start(file_start)
                .length(length)
                .build()?,
        )
        .runtime(
            AddressRange::builder()
                .start(runtime_start)
                .length(length)
                .build()?,
        )
        .build()?)
}
