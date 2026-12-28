//! What the loader refuses, and how: a typed error naming the part of the image, never a panic.

use precision_loader::{ImagePart, LoadError, Loader};
use precision_loader_object::ObjectLoader;
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

use crate::support::{
    Blob, CODE, ImageBuilder, READ_ONLY_DATA, SampleOptions, SectionSpec, sample_image,
};

fn load(bytes: &[u8]) -> Result<precision_loader::LoadedImage, LoadError> {
    ObjectLoader.load(bytes, &ResourceBounds::default())
}

fn code_section(rva: u32) -> SectionSpec {
    SectionSpec {
        name: ".text",
        rva,
        virtual_size: 0x10,
        characteristics: CODE,
        data: vec![0x90; 0x10],
    }
}

#[test]
fn bytes_that_are_not_an_image_are_refused_as_such() {
    for input in [&b""[..], b"MZ", b"not an executable at all", &[0_u8; 4096]] {
        assert!(
            matches!(load(input), Err(LoadError::NotAnImage { .. })),
            "{} bytes",
            input.len()
        );
    }
}

#[test]
fn a_64_bit_image_is_refused_as_unsupported() {
    let bytes = ImageBuilder::new()
        .optional_magic(0x020b)
        .section(code_section(0x1000))
        .build();

    assert!(matches!(load(&bytes), Err(LoadError::Unsupported64Bit)));
}

#[test]
fn an_optional_header_with_an_unknown_magic_is_not_an_image() {
    let bytes = ImageBuilder::new()
        .optional_magic(0x0107)
        .section(code_section(0x1000))
        .build();

    assert!(matches!(load(&bytes), Err(LoadError::NotAnImage { .. })));
}

#[test]
fn an_input_above_the_size_bound_is_refused_before_it_is_read() {
    let bytes = sample_image(SampleOptions::default());
    let bounds = ResourceBounds::builder()
        .input_size_bytes(bytes.len() as u64 - 1)
        .build();

    let error = ObjectLoader.load(&bytes, &bounds).unwrap_err();

    assert!(matches!(
        error,
        LoadError::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::InputSize,
            ..
        })
    ));
}

#[test]
fn an_input_exactly_at_the_size_bound_is_read() {
    let bytes = sample_image(SampleOptions::default());
    let bounds = ResourceBounds::builder()
        .input_size_bytes(bytes.len() as u64)
        .build();

    assert!(ObjectLoader.load(&bytes, &bounds).is_ok());
}

#[test]
fn a_section_whose_data_the_input_does_not_reach_is_a_truncation() {
    let bytes = sample_image(SampleOptions::default());
    let cut = &bytes[..bytes.len() - 0x300];

    let error = load(cut).unwrap_err();

    assert!(matches!(
        error,
        LoadError::Truncated {
            part: ImagePart::SectionTable,
            ..
        }
    ));
}

#[test]
fn headers_larger_than_the_input_are_a_truncation() {
    let bytes = ImageBuilder::new()
        .headers_size(0x10_000)
        .section(code_section(0x1000))
        .build();

    let error = load(&bytes[..0x400]).unwrap_err();

    assert!(matches!(
        error,
        LoadError::Truncated {
            part: ImagePart::Headers,
            length: 0x10_000,
            ..
        }
    ));
}

#[test]
fn more_sections_than_the_entry_bound_are_refused() {
    let bytes = sample_image(SampleOptions::default());
    let bounds = ResourceBounds::builder().entry_count(3).build();

    let error = ObjectLoader.load(&bytes, &bounds).unwrap_err();

    assert!(matches!(
        error,
        LoadError::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::EntryCount,
            attempted: 4,
            ..
        })
    ));
}

#[test]
fn sections_that_share_addresses_cannot_be_mapped() {
    let bytes = ImageBuilder::new()
        .section(code_section(0x1000))
        .section(code_section(0x1000))
        .build();

    assert!(matches!(load(&bytes), Err(LoadError::Mapping(_))));
}

#[test]
fn more_relocations_than_the_entry_bound_are_refused() {
    let mut relocations = Blob::new();
    relocations
        .dword(0, 0x1000)
        .dword(4, 20)
        .word(8, 0x3010)
        .word(10, 0x3020)
        .word(12, 0x3030)
        .word(14, 0x3040)
        .word(16, 0x3050)
        .word(18, 0);
    let bytes = ImageBuilder::new()
        .section(code_section(0x1000))
        .section(SectionSpec {
            name: ".reloc",
            rva: 0x2000,
            virtual_size: 0x200,
            characteristics: READ_ONLY_DATA,
            data: relocations.into_bytes(),
        })
        .directory(5, 0x2000, 20)
        .build();
    let within = ResourceBounds::builder().entry_count(5).build();
    let tight = ResourceBounds::builder().entry_count(4).build();

    assert_eq!(
        ObjectLoader
            .load(&bytes, &within)
            .unwrap()
            .relocations()
            .len(),
        5
    );
    let error = ObjectLoader.load(&bytes, &tight).unwrap_err();

    assert!(matches!(
        error,
        LoadError::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::EntryCount,
            attempted: 5,
            ..
        })
    ));
}

#[test]
fn a_list_of_callbacks_without_a_terminator_is_malformed() {
    let mut tables = Blob::new();
    tables
        .dword(0x00, 0x0040_2000)
        .dword(0x04, 0x0040_2010)
        .dword(0x08, 0x0040_2010)
        .dword(0x0c, 0x0040_2018)
        .dword(0x10, 0)
        .dword(0x14, 0)
        .dword(0x18, 0x0040_1000)
        .dword(0x1c, 0x0040_1004);
    let bytes = ImageBuilder::new()
        .section(code_section(0x1000))
        .section(SectionSpec {
            name: ".rdata",
            rva: 0x2000,
            virtual_size: 0x20,
            characteristics: READ_ONLY_DATA,
            data: tables.into_bytes(),
        })
        .directory(9, 0x2000, 0x18)
        .build();

    let error = load(&bytes).unwrap_err();

    assert!(matches!(
        error,
        LoadError::Malformed {
            part: ImagePart::Tls,
            ..
        }
    ));
}

#[test]
fn an_implicit_length_does_not_make_missing_file_bytes_available() {
    let bytes = sample_image(SampleOptions {
        implicit_directory_lengths: true,
        ..SampleOptions::default()
    });
    assert!(matches!(
        load(&bytes[..bytes.len() - 1]),
        Err(LoadError::Truncated {
            part: ImagePart::SectionTable,
            ..
        })
    ));
}

#[test]
fn a_directory_cannot_cross_the_raw_or_explicit_virtual_end_of_its_section() {
    for (virtual_size, offset) in [(0, 0x1f8), (8, 0)] {
        let mut block = Blob::new();
        block.dword(offset, 0x1000).dword(offset + 4, 12);
        let bytes = ImageBuilder::new()
            .section(SectionSpec {
                name: ".reloc",
                rva: 0x2000,
                virtual_size,
                characteristics: READ_ONLY_DATA,
                data: block.into_bytes(),
            })
            .section(SectionSpec {
                virtual_size: 0,
                ..code_section(0x3000)
            })
            .directory(5, 0x2000 + u32::try_from(offset).unwrap(), 12)
            .build();

        assert!(matches!(
            load(&bytes),
            Err(LoadError::Malformed {
                part: ImagePart::Relocations,
                ..
            })
        ));
    }
}

#[test]
fn a_directory_that_points_where_no_section_lies_is_malformed() {
    let bytes = ImageBuilder::new()
        .section(code_section(0x1000))
        .directory(9, 0x9000, 0x18)
        .build();

    assert!(matches!(
        load(&bytes),
        Err(LoadError::Malformed {
            part: ImagePart::Tls,
            ..
        })
    ));
}

#[test]
fn a_callback_list_address_below_the_image_base_is_malformed() {
    let mut tables = Blob::new();
    tables.dword(0x0c, 0x0010_0000);
    let bytes = ImageBuilder::new()
        .section(code_section(0x1000))
        .section(SectionSpec {
            name: ".rdata",
            rva: 0x2000,
            virtual_size: 0x200,
            characteristics: READ_ONLY_DATA,
            data: tables.into_bytes(),
        })
        .directory(9, 0x2000, 0x18)
        .build();

    assert!(matches!(
        load(&bytes),
        Err(LoadError::Malformed {
            part: ImagePart::Tls,
            ..
        })
    ));
}

#[test]
fn an_error_is_displayable_and_names_the_part() {
    let bytes = ImageBuilder::new()
        .section(code_section(0x1000))
        .directory(9, 0x9000, 0x18)
        .build();

    let error = load(&bytes).unwrap_err();

    assert!(error.to_string().contains("thread local storage directory"));
}
