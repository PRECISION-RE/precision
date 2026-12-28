//! Base relocation blocks are walked by their declared length, including an odd number of words.

use precision_loader::{ImagePart, LoadError, Loader, Relocation, RelocationKind};
use precision_loader_object::ObjectLoader;
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

use crate::support::{Blob, CODE, ImageBuilder, READ_ONLY_DATA, SectionSpec, address};

fn image(data: Vec<u8>) -> Vec<u8> {
    let size = u32::try_from(data.len()).unwrap();
    ImageBuilder::new()
        .section(SectionSpec {
            name: ".text",
            rva: 0x1000,
            virtual_size: 0x200,
            characteristics: CODE,
            data: vec![0x90; 0x200],
        })
        .section(SectionSpec {
            name: ".reloc",
            rva: 0x2000,
            virtual_size: 0x200,
            characteristics: READ_ONLY_DATA,
            data,
        })
        .directory(5, 0x2000, size)
        .build()
}

fn unpadded() -> Vec<u8> {
    let mut table = Blob::new();
    table
        .dword(0, 0x1000)
        .dword(4, 10)
        .word(8, 0x3010)
        .dword(10, 0x2000)
        .dword(14, 14)
        .word(18, 0x3020)
        .word(20, 0x3030)
        .word(22, 0x3040)
        .dword(24, 0x1000)
        .dword(28, 12)
        .word(32, 0x3050)
        .word(34, 0);
    image(table.into_bytes())
}

#[test]
fn the_next_header_follows_the_last_complete_word_without_discarding_an_entry() {
    let bytes = unpadded();
    let loaded = ObjectLoader
        .load(&bytes, &ResourceBounds::default())
        .unwrap();
    let expected = [0x1010, 0x2020, 0x2030, 0x2040, 0x1050].map(|rva| {
        Relocation::builder()
            .address(address(rva))
            .kind(RelocationKind::HighLow)
            .build()
    });
    assert_eq!(loaded.relocations(), expected);
}

#[test]
fn the_entry_limit_includes_the_last_odd_word() {
    let bounds = ResourceBounds::builder().entry_count(4).build();
    let error = ObjectLoader.load(&unpadded(), &bounds).unwrap_err();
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
fn partial_headers_partial_words_short_blocks_and_wrapped_addresses_are_refused() {
    for (page, size, bytes) in [
        (0x1000, 10, 7),
        (0x1000, 0, 10),
        (0x1000, 8, 8),
        (0x1000, 9, 9),
        (0x1000, 11, 11),
        (0x1000, 12, 10),
        (0x1000, u32::MAX, 10),
        (u32::MAX, 10, 10),
        (0x1000, 10, 12),
    ] {
        let mut table = Blob::new();
        table.dword(0, page).dword(4, size).word(8, 0x3010);
        let mut data = table.into_bytes();
        data.resize(bytes, 0);
        let error = ObjectLoader
            .load(&image(data), &ResourceBounds::default())
            .unwrap_err();
        assert!(
            matches!(
                error,
                LoadError::Malformed {
                    part: ImagePart::Relocations,
                    ..
                }
            ),
            "page {page:#x}, size {size}, available {bytes}: {error:?}"
        );
    }
}
