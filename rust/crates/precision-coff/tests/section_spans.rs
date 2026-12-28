//! Checked section spans: file-image ranges and bytes of section-relative offsets.

use std::error::Error;

use object::SectionIndex;
use precision_binary_model::{ByteCount, FileOffset, StageAddress, StageRange};
use precision_coff::{CoffMaterial, CoffSectionOffset, CoffSectionRangeError, CoffSectionSpan};
use precision_pass_host::PassBudget;

mod support;

use support::{context, object, section};

/// The span of section one at `offset` for `length` bytes, or the refusal that the section reports.
fn span_of(
    bytes: &[u8],
    offset: u32,
    length: u64,
) -> Result<Result<CoffSectionSpan<'_>, CoffSectionRangeError>, Box<dyn Error>> {
    let ctx = context();
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(bytes, &mut budget)?;
    let section = material
        .section(SectionIndex(1), &mut budget)?
        .ok_or("section one is absent")?;
    Ok(section.span(CoffSectionOffset::new(offset), ByteCount::new(length)))
}

#[test]
fn a_backed_offset_maps_to_its_file_image_position_and_its_bytes() -> Result<(), Box<dyn Error>> {
    let bytes = object(&[section(0, &[1, 2, 3, 4, 5, 6, 7, 8], &[])], &[]);

    let span = span_of(&bytes, 2, 3)??;

    // The one section starts its data after the 20-byte header and one 40-byte section header.
    let expected = StageRange::new(StageAddress::FileImage(FileOffset::new(62)), 3)?;
    assert_eq!(span.range, expected);
    assert_eq!(span.bytes, &[3, 4, 5]);
    Ok(())
}

#[test]
fn the_end_of_the_backing_is_admitted_and_one_byte_past_it_is_refused() -> Result<(), Box<dyn Error>>
{
    let bytes = object(&[section(0, &[0; 8], &[])], &[]);

    assert!(span_of(&bytes, 7, 1)?.is_ok());
    assert!(matches!(
        span_of(&bytes, 7, 2)?,
        Err(CoffSectionRangeError::OutsideBacking {
            section: SectionIndex(1),
            offset,
            length,
            backed,
        }) if offset == CoffSectionOffset::new(7)
            && length == ByteCount::new(2)
            && backed == ByteCount::new(8)
    ));
    Ok(())
}

#[test]
fn an_unbacked_section_refuses_the_span_and_names_the_section() -> Result<(), Box<dyn Error>> {
    let mut bytes = object(&[section(0, &[0; 8], &[])], &[]);
    // SizeOfRawData (byte 36) and PointerToRawData (byte 40) are zeroed: the section declares no backing.
    bytes[36..44].copy_from_slice(&[0; 8]);

    assert!(matches!(
        span_of(&bytes, 0, 1)?,
        Err(CoffSectionRangeError::Unbacked {
            section: SectionIndex(1)
        })
    ));
    Ok(())
}

#[test]
fn an_empty_span_is_its_own_refusal_not_a_range() -> Result<(), Box<dyn Error>> {
    let bytes = object(&[section(0, &[0; 8], &[])], &[]);

    assert!(matches!(
        span_of(&bytes, 3, 0)?,
        Err(CoffSectionRangeError::Empty {
            section: SectionIndex(1),
            offset,
        }) if offset == CoffSectionOffset::new(3)
    ));
    Ok(())
}
