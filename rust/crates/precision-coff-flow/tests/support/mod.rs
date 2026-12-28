//! Original COFF object helpers and pass context of the rooted flow tests, over the shared object builder.

use precision_fixtures::DATA_CHARACTERISTICS;
use precision_fixtures::{
    FixtureRelocation, FixtureSection, FixtureSymbol, object_with_addresses as shared_object,
};
use precision_pass_host::PassContext;
use precision_resource_bounds::ResourceBounds;

pub(crate) fn context(bounds: ResourceBounds) -> PassContext {
    precision_fixtures::checked_pass_context(
        &bounds,
        precision_coff::CoffMaterial::resource_declarations(),
    )
}

/// A single-section object whose one symbol is undefined, with `relocations` as `(offset, type)` pairs.
pub(crate) fn object(code: &[u8], relocations: &[(u32, u16)]) -> Vec<u8> {
    object_with_symbol(code, relocations, None, 0, 0)
}

/// An object whose target symbol sits in `symbol_section` at `symbol_value`.
///
/// `other` adds a second, data section after the text section when present.
pub(crate) fn object_with_symbol(
    code: &[u8],
    relocations: &[(u32, u16)],
    other: Option<&[u8]>,
    symbol_section: i16,
    symbol_value: u32,
) -> Vec<u8> {
    object_with_addresses(code, relocations, other, 0, 0, symbol_section, symbol_value)
}

/// An object as [`object_with_symbol`], whose text and other sections carry the given header addresses.
pub(crate) fn object_with_addresses(
    code: &[u8],
    relocations: &[(u32, u16)],
    other: Option<&[u8]>,
    text_address: u32,
    other_address: u32,
    symbol_section: i16,
    symbol_value: u32,
) -> Vec<u8> {
    let relocations: Vec<(u32, u16, u32)> = relocations
        .iter()
        .map(|(offset, typ)| (*offset, *typ, 0))
        .collect();
    object_with_symbols(
        code,
        &relocations,
        other,
        text_address,
        other_address,
        &[(symbol_section, symbol_value)],
    )
}

/// An object whose relocations name symbols by index, and whose symbols sit at `(section, value)` pairs.
///
/// Each relocation is `(offset, type, symbol index)`.
/// Every symbol is an external record of the object.
pub(crate) fn object_with_symbols(
    code: &[u8],
    relocations: &[(u32, u16, u32)],
    other: Option<&[u8]>,
    text_address: u32,
    other_address: u32,
    symbols: &[(i16, u32)],
) -> Vec<u8> {
    let text = FixtureSection {
        name: (*b".text\0\0\0").into(),
        characteristics: precision_fixtures::TEXT_CHARACTERISTICS,
        bytes: code.to_vec(),
        relocations: relocations
            .iter()
            .map(|&(offset, typ, symbol)| FixtureRelocation {
                offset,
                typ,
                symbol,
            })
            .collect(),
    };
    let mut sections = vec![text];
    let mut addresses = vec![text_address];
    if let Some(other) = other {
        sections.push(FixtureSection {
            name: (*b".other\0\0").into(),
            characteristics: DATA_CHARACTERISTICS,
            bytes: other.to_vec(),
            relocations: Vec::new(),
        });
        addresses.push(other_address);
    }
    let symbols: Vec<FixtureSymbol> = symbols
        .iter()
        .map(|&(section, value)| FixtureSymbol::ExternalLabel { section, value })
        .collect();
    shared_object(&sections, &addresses, &symbols)
}
