//! Texts among the addresses instructions carry, and the numbers, addresses and code that read as characters.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "synthetic fixture assertions"
)]

use precision_binary_model::VirtualAddress;
use precision_decoder_iced_x86::IcedDecoder;
use precision_fixtures::{DATA_ADDRESS, SMALL_IMAGE_TEXT_ADDRESS, code_and_data_image};
use precision_loader::Loader;
use precision_loader_object::ObjectLoader;
use precision_pass_host::{Pass, PassIdentity};
use precision_resource_bounds::ResourceBounds;
use precision_static_analysis::{RecursiveAnalysis, StaticAnalysis, StringEncoding};

/// Code that pushes each of the `addresses` and returns.
fn pushes(addresses: &[u64]) -> Vec<u8> {
    let mut code = Vec::new();
    for address in addresses {
        code.push(0x68);
        code.extend(u32::try_from(*address).unwrap().to_le_bytes());
    }
    code.push(0xc3);
    code
}

fn analyze(bytes: &[u8], entries: &[VirtualAddress]) -> StaticAnalysis {
    let image = ObjectLoader
        .load(bytes, &ResourceBounds::default())
        .unwrap();
    let pass = RecursiveAnalysis::builder()
        .identity(PassIdentity::built_in("string-test").unwrap())
        .decoder(&IcedDecoder)
        .image(&image)
        .bytes(bytes)
        .additional_entries(entries)
        .build();
    let context = precision_fixtures::checked_pass_context(
        &ResourceBounds::default(),
        pass.resource_declarations(),
    );
    pass.run(&context).unwrap().continue_value().unwrap()
}

/// Texts of an image whose code pushes each of the `addresses`, over `data`.
fn texts(addresses: &[u64], data: &[u8]) -> Vec<(u64, StringEncoding, String)> {
    analyze(&code_and_data_image(&pushes(addresses), data), &[])
        .strings
        .into_iter()
        .map(|text| (text.address.get(), text.encoding, text.text))
        .collect()
}

fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[test]
fn single_byte_text_is_never_also_read_as_two_byte_text() {
    assert_eq!(
        texts(&[DATA_ADDRESS], b"Configuration\0\0\0"),
        [(
            DATA_ADDRESS,
            StringEncoding::Ascii,
            "Configuration".to_owned()
        )]
    );
}

#[test]
fn two_byte_text_of_one_language_is_kept() {
    for text in [
        "Configuration",
        "\u{8a2d}\u{5b9a}\u{3092}\u{4fdd}\u{5b58}",
        "\u{41f}\u{430}\u{43f}\u{43a}\u{430}",
    ] {
        assert_eq!(
            texts(&[DATA_ADDRESS], &wide(text)),
            [(DATA_ADDRESS, StringEncoding::Utf16Le, text.to_owned())]
        );
    }
}

#[test]
fn numbers_are_not_two_byte_text() {
    let floats: Vec<u8> = [586.3_f32, 1378.0, 586.7, 1410.5]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    for data in [&floats, &[1; 10].to_vec()] {
        let expected: &[(u64, StringEncoding, String)] = &[];
        assert_eq!(texts(&[DATA_ADDRESS], data), expected, "{data:02x?}");
    }
}

#[test]
fn addresses_of_the_image_are_not_two_byte_text() {
    // The data section is moved to 0x405000, so each address in it is one common Han character and `@`.
    let words: Vec<u8> = [0x0040_5009_u32, 0x0040_500b, 0x0040_500d]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    let mut bytes = code_and_data_image(&pushes(&[0x0040_5000]), &words);
    bytes[0x1ac..0x1b0].copy_from_slice(&0x5000_u32.to_le_bytes());
    bytes[0xd0..0xd4].copy_from_slice(&0x6000_u32.to_le_bytes());
    assert_eq!(analyze(&bytes, &[]).strings, vec![]);
    // The same bytes are a text when the last word is none of the image.
    bytes[0x408..0x40c].copy_from_slice(&0x5019_500d_u32.to_le_bytes());
    assert_eq!(analyze(&bytes, &[]).strings.len(), 1);
}

#[test]
fn two_byte_text_starts_at_an_even_address() {
    let mut data = vec![0xff];
    data.extend(wide("\u{8a2d}\u{5b9a}\u{3092}\u{4fdd}\u{5b58}"));
    let expected: &[(u64, StringEncoding, String)] = &[];
    assert_eq!(texts(&[DATA_ADDRESS + 1], &data), expected);
}

#[test]
fn the_end_of_a_text_is_a_text_only_beside_the_whole_one() {
    let whole = (
        DATA_ADDRESS,
        StringEncoding::Ascii,
        "Configuration".to_owned(),
    );
    let end = (
        DATA_ADDRESS + 6,
        StringEncoding::Ascii,
        "uration".to_owned(),
    );
    let data = b"Configuration\0";
    let expected: &[(u64, StringEncoding, String)] = &[];
    assert_eq!(texts(&[DATA_ADDRESS + 6], data), expected);
    assert_eq!(texts(&[DATA_ADDRESS, DATA_ADDRESS + 6], data), [whole, end]);
}

#[test]
fn a_two_byte_text_right_after_a_single_byte_one_is_a_text() {
    let mut data = b"abc\0".to_vec();
    data.extend(wide("Configuration"));
    assert_eq!(
        texts(&[DATA_ADDRESS + 4], &data),
        [(
            DATA_ADDRESS + 4,
            StringEncoding::Utf16Le,
            "Configuration".to_owned()
        )]
    );
}

#[test]
fn recovered_code_that_reads_as_characters_is_no_text() {
    // 0x401020: push 0x60; push eax, four times; pop eax; inc eax; push 0, whose operand ends the characters.
    let start = SMALL_IMAGE_TEXT_ADDRESS + 0x20;
    let mut code = pushes(&[start]);
    code.resize(0x20, 0xcc);
    code.extend(b"j`PPPPX@j\0");
    code.push(0xc3);
    let image = code_and_data_image(&code, &[]);
    let analysis = analyze(&image, &[VirtualAddress::new(start)]);
    assert_eq!(analysis.functions.len(), 2);
    assert_eq!(analysis.strings, vec![]);
}

/// Texts of an image whose code reads each of the `addresses` by value, over `data`.
fn texts_read(addresses: &[u64], data: &[u8]) -> Vec<(u64, String)> {
    let mut code = Vec::new();
    for address in addresses {
        // mov ecx, [address]
        code.extend([0x8b, 0x0d]);
        code.extend(u32::try_from(*address).unwrap().to_le_bytes());
    }
    code.push(0xc3);
    analyze(&code_and_data_image(&code, data), &[])
        .strings
        .into_iter()
        .map(|text| (text.address.get(), text.text))
        .collect()
}

#[test]
fn printable_bytes_of_a_number_before_a_text_are_no_part_of_it() {
    // The address 0x71141e18, then the number 41 47.
    for before in [&[0x18, 0x1e, 0x14, 0x71][..], &[0, 0, 0x47, 0x41]] {
        let mut data = before.to_vec();
        data.extend(b"Configuration\0");
        assert_eq!(
            texts(&[DATA_ADDRESS + 4], &data),
            [(
                DATA_ADDRESS + 4,
                StringEncoding::Ascii,
                "Configuration".to_owned()
            )],
            "{before:02x?}"
        );
    }
}

#[test]
fn a_number_that_points_near_the_start_of_a_text_states_no_text() {
    let expected: &[(u64, StringEncoding, String)] = &[];
    assert_eq!(texts(&[DATA_ADDRESS + 3], b"Configuration\0"), expected);
}

#[test]
fn the_parts_of_a_text_copied_word_by_word_are_one_text() {
    assert_eq!(
        texts_read(
            &[DATA_ADDRESS, DATA_ADDRESS + 4, DATA_ADDRESS + 8],
            b"Configurate\0"
        ),
        [(DATA_ADDRESS, "Configurate".to_owned())]
    );
}

#[test]
fn a_number_that_code_reads_is_no_text() {
    // 0.9 as a floating-point number, then two-byte numbers that read as `¨dD_!`.
    let data = [
        0x66, 0x66, 0x66, 0x3f, 0, 0, 0, 0, 0xa8, 0, 0x64, 0, 0x44, 0, 0x5f, 0, 0x21, 0, 0, 0,
    ];
    assert_eq!(texts_read(&[DATA_ADDRESS, DATA_ADDRESS + 8], &data), []);
    // Small numbers, one byte each, before others that read as Cyrillic.
    let bytes = [1, 1, 1, 1, 1, 1, 1, 1, 0x60, 4, 0x71, 0, 9, 2, 0, 0];
    assert_eq!(texts_read(&[DATA_ADDRESS + 2], &bytes), []);
    assert_eq!(
        texts_read(&[DATA_ADDRESS], b"SAVE\0"),
        [(DATA_ADDRESS, "SAVE".to_owned())]
    );
}

#[test]
fn a_text_of_kana_alone_is_not_read_as_single_bytes() {
    for text in [
        "\u{304a}\u{3057}\u{307e}\u{3044}",
        "\u{3057}\u{304b}\u{305f}\u{306a}\u{3044}",
    ] {
        assert_eq!(
            texts(&[DATA_ADDRESS], &wide(text)),
            [(DATA_ADDRESS, StringEncoding::Utf16Le, text.to_owned())]
        );
    }
}

#[test]
fn a_date_and_a_language_without_a_legacy_encoding_are_texts() {
    for text in [
        "\u{a9} 2004-2005",
        "\u{938}\u{947}\u{91f}\u{93f}\u{902}\u{917}",
        "\u{219}terge",
    ] {
        assert_eq!(
            texts(&[DATA_ADDRESS], &wide(text)),
            [(DATA_ADDRESS, StringEncoding::Utf16Le, text.to_owned())]
        );
    }
}

#[test]
fn the_report_counts_the_characters_it_refuses() {
    let analysis = analyze(
        &code_and_data_image(
            &pushes(&[DATA_ADDRESS, DATA_ADDRESS + 0x20]),
            &[wide("\u{41d}\u{3c1}\u{41d}\u{3c1}"), vec![0; 0x20]].concat(),
        ),
        &[],
    );
    assert_eq!(analysis.strings, vec![]);
    assert_eq!(analysis.refused_string_count, 1);
}
