//! Sections, their ranges and permissions, and the mapping of the file onto the loaded image.

use precision_binary_model::{
    FileOffset, ImageStage, RelativeVirtualAddress, StageAddress, VirtualAddress,
};
use precision_loader::{Loader, Machine};
use precision_loader_object::ObjectLoader;
use precision_resource_bounds::ResourceBounds;

use crate::support::{IMAGE_BASE, SampleOptions, address, sample_image};

fn load() -> (Vec<u8>, precision_loader::LoadedImage) {
    let bytes = sample_image(SampleOptions::default());
    let image = ObjectLoader
        .load(&bytes, &ResourceBounds::default())
        .unwrap();
    (bytes, image)
}

#[test]
fn the_image_is_anchored_on_the_sha256_of_its_bytes() {
    let (bytes, image) = load();

    assert_eq!(
        image.identity(),
        precision_binary_model::InputIdentity::of_content(&bytes)
    );
}

#[test]
fn the_machine_the_base_and_the_entry_point_are_read_from_the_headers() {
    let (_, image) = load();

    assert_eq!(image.machine(), Machine::I386);
    assert_eq!(
        image.image_base(),
        VirtualAddress::new(u64::from(IMAGE_BASE))
    );
    assert_eq!(
        image.entry_point().map(RelativeVirtualAddress::get),
        Some(0x1000)
    );
}

#[test]
fn the_sections_are_listed_in_the_order_of_the_table_with_their_ranges() {
    let (_, image) = load();

    let listed: Vec<(String, u64, u64)> = image
        .sections()
        .iter()
        .map(|section| {
            (
                section.name().to_string(),
                section.runtime_range().start().get(),
                section.runtime_range().end_exclusive(),
            )
        })
        .collect();
    assert_eq!(
        listed,
        [
            (".text".to_owned(), 0x40_1000, 0x40_1400),
            (".rdata".to_owned(), 0x40_2000, 0x40_2800),
            (".data".to_owned(), 0x40_3000, 0x40_4000),
            (".reloc".to_owned(), 0x40_4000, 0x40_4200),
        ]
    );
}

#[test]
fn the_permissions_follow_the_characteristics_of_the_section() {
    let (_, image) = load();

    let rights = |name: &str| {
        let permissions = image.section_named(name).unwrap().permissions();
        (
            permissions.readable(),
            permissions.writable(),
            permissions.executable(),
        )
    };
    assert_eq!(rights(".text"), (true, false, true));
    assert_eq!(rights(".rdata"), (true, false, false));
    assert_eq!(rights(".data"), (true, true, false));
}

#[test]
fn a_section_holds_in_the_file_the_data_it_has_up_to_its_virtual_size() {
    let (bytes, image) = load();

    let data = image.section_named(".data").unwrap();
    assert_eq!(data.runtime_range().length(), 0x1000);
    assert_eq!(data.file_range().map(|range| range.length()), Some(0x200));
    assert_eq!(image.section_bytes(&bytes, data).len(), 0x200);
    assert_eq!(image.section_bytes(&bytes, data).first(), Some(&0xAA));
    let text = image.section_named(".text").unwrap();
    assert_eq!(image.section_bytes(&bytes, text).len(), 0x400);
}

#[test]
fn the_mapping_translates_the_headers_and_the_section_data_both_ways() {
    let (_, image) = load();
    let mapping = image.mapping();

    assert_eq!(
        mapping
            .file_offset_to_runtime_address(FileOffset::new(0))
            .unwrap(),
        VirtualAddress::new(u64::from(IMAGE_BASE))
    );
    let text = image.section_named(".text").unwrap();
    let text_file_start = text.file_range().unwrap().start();
    assert_eq!(
        mapping
            .file_offset_to_runtime_address(text_file_start)
            .unwrap(),
        address(0x1000)
    );
    assert_eq!(
        mapping
            .translate(
                StageAddress::RuntimeImage(address(0x1010)),
                ImageStage::FileImage
            )
            .unwrap(),
        StageAddress::FileImage(FileOffset::new(text_file_start.get() + 0x10))
    );
}

#[test]
fn memory_beyond_the_raw_data_of_a_section_has_no_file_counterpart() {
    let (_, image) = load();

    assert!(
        image
            .mapping()
            .runtime_address_to_file_offset(address(0x3000 + 0x300))
            .is_err()
    );
}

#[test]
fn a_machine_other_than_x86_is_reported_by_its_number() {
    let bytes = crate::support::ImageBuilder::new()
        .machine(0x01c4)
        .section(crate::support::SectionSpec {
            name: ".text",
            rva: 0x1000,
            virtual_size: 0x10,
            characteristics: crate::support::CODE,
            data: vec![0; 0x10],
        })
        .build();

    let image = ObjectLoader
        .load(&bytes, &ResourceBounds::default())
        .unwrap();

    assert_eq!(image.machine(), Machine::Other(0x01c4));
}

#[test]
fn a_section_whose_raw_size_exceeds_its_virtual_size_covers_its_raw_size() {
    let bytes = crate::support::ImageBuilder::new()
        .section(crate::support::SectionSpec {
            name: ".rsrc",
            rva: 0x1000,
            virtual_size: 0x10,
            characteristics: crate::support::READ_ONLY_DATA,
            data: vec![7; 0x100],
        })
        .build();

    let image = ObjectLoader
        .load(&bytes, &ResourceBounds::default())
        .unwrap();

    let section = image.section_named(".rsrc").unwrap();
    assert_eq!(section.runtime_range().length(), 0x200);
    assert_eq!(
        section.file_range().map(|range| range.length()),
        Some(0x200)
    );
}
