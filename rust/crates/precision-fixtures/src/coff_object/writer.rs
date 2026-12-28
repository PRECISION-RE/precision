use object::pe::{IMAGE_FILE_MACHINE_I386, IMAGE_SIZEOF_FILE_HEADER, IMAGE_SIZEOF_SECTION_HEADER};

use super::constants::RELOCATION_BYTES;
use super::section_names::encode_names;
use super::symbol_record::push_symbol;
use super::{FixtureSection, FixtureSymbol};

/// Fills `bytes` with `fill` up to `length`; a buffer already at or past `length` is left as it is.
pub fn pad_to(bytes: &mut Vec<u8>, length: usize, fill: u8) {
    if bytes.len() < length {
        bytes.resize(length, fill);
    }
}

/// Serializes the sections and symbols as one original COFF object file, with zero section addresses.
pub fn object(sections: &[FixtureSection], symbols: &[FixtureSymbol]) -> Vec<u8> {
    object_with_addresses(sections, &[], symbols)
}

/// Serializes the sections and symbols as one original COFF object file.
///
/// The section header of section `n` carries `addresses[n]` as its virtual address, zero when none is given.
pub fn object_with_addresses(
    sections: &[FixtureSection],
    addresses: &[u32],
    symbols: &[FixtureSymbol],
) -> Vec<u8> {
    let (string_table, name_fields) = encode_names(sections);
    let mut data_pointer = IMAGE_SIZEOF_FILE_HEADER + IMAGE_SIZEOF_SECTION_HEADER * sections.len();
    let mut data_pointers = Vec::new();
    for section in sections {
        data_pointers.push(data_pointer);
        data_pointer += section.bytes.len();
    }
    let mut relocation_pointers = Vec::new();
    for section in sections {
        relocation_pointers.push(data_pointer);
        data_pointer += RELOCATION_BYTES * section.relocations.len();
    }
    let symbol_pointer = data_pointer;
    let symbol_count: usize = symbols
        .iter()
        .map(|symbol| 1 + usize::from(symbol.typing().1))
        .sum();
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&IMAGE_FILE_MACHINE_I386.0.to_le_bytes());
    bytes.extend_from_slice(&half(sections.len()).to_le_bytes());
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.extend_from_slice(&word(symbol_pointer).to_le_bytes());
    bytes.extend_from_slice(&word(symbol_count).to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    let headed = sections
        .iter()
        .zip(&name_fields)
        .zip(data_pointers.iter().zip(&relocation_pointers));
    for (index, ((section, name), (&data_at, &relocation_at))) in headed.enumerate() {
        let address = addresses.get(index).copied().unwrap_or(0);
        bytes.extend_from_slice(name);
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes.extend_from_slice(&address.to_le_bytes());
        bytes.extend_from_slice(&word(section.bytes.len()).to_le_bytes());
        bytes.extend_from_slice(&word(data_at).to_le_bytes());
        bytes.extend_from_slice(&word(relocation_at).to_le_bytes());
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes.extend_from_slice(&half(section.relocations.len()).to_le_bytes());
        bytes.extend_from_slice(&0_u16.to_le_bytes());
        bytes.extend_from_slice(&section.characteristics.to_le_bytes());
    }
    for section in sections {
        bytes.extend_from_slice(&section.bytes);
    }
    for section in sections {
        for relocation in &section.relocations {
            bytes.extend_from_slice(&relocation.offset.to_le_bytes());
            bytes.extend_from_slice(&relocation.symbol.to_le_bytes());
            bytes.extend_from_slice(&relocation.typ.to_le_bytes());
        }
    }
    for (index, symbol) in symbols.iter().enumerate() {
        push_symbol(&mut bytes, index, symbol, sections);
    }
    bytes.extend_from_slice(&string_table);
    bytes
}

/// A file offset or count of the object file as its four-byte field.
fn word(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// A count of the object file as its two-byte field.
fn half(value: usize) -> u16 {
    u16::try_from(value).unwrap_or(u16::MAX)
}
