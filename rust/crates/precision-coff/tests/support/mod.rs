//! Original COFF object helpers of the precision-coff tests, over the shared object builder.

use precision_fixtures::{FixtureRelocation, FixtureSection, FixtureSymbol, object_with_addresses};
use precision_pass_host::PassContext;
use precision_resource_bounds::ResourceBounds;

/// The section name written in every header; names carry no meaning for these refusals.
const SECTION_NAME: [u8; 8] = *b".sec\0\0\0\0";

/// One section of a fixture object: its virtual address, its data and its `(offset, type, symbol)` relocations.
pub(crate) struct Section {
    pub(crate) virtual_address: u32,
    pub(crate) data: Vec<u8>,
    pub(crate) relocations: Vec<(u32, u16, u32)>,
}

pub(crate) fn section(
    virtual_address: u32,
    data: &[u8],
    relocations: &[(u32, u16, u32)],
) -> Section {
    Section {
        virtual_address,
        data: data.to_vec(),
        relocations: relocations.to_vec(),
    }
}

/// An I386 object whose sections carry the given relocations and whose primary symbols are `symbols`.
///
/// Each symbol is its section number and its value, and its position is its raw table index.
pub(crate) fn object(sections: &[Section], symbols: &[(i16, u32)]) -> Vec<u8> {
    let shared_sections: Vec<FixtureSection> = sections
        .iter()
        .map(|section| FixtureSection {
            name: SECTION_NAME.into(),
            characteristics: precision_fixtures::TEXT_CHARACTERISTICS,
            bytes: section.data.clone(),
            relocations: section
                .relocations
                .iter()
                .map(|&(offset, typ, symbol)| FixtureRelocation {
                    offset,
                    typ,
                    symbol,
                })
                .collect(),
        })
        .collect();
    let addresses: Vec<u32> = sections
        .iter()
        .map(|section| section.virtual_address)
        .collect();
    let shared_symbols: Vec<FixtureSymbol> = symbols
        .iter()
        .map(|&(section, value)| FixtureSymbol::ExternalLabel { section, value })
        .collect();
    object_with_addresses(&shared_sections, &addresses, &shared_symbols)
}

pub(crate) fn context() -> PassContext {
    let bounds = ResourceBounds::default();
    precision_fixtures::checked_pass_context(
        &bounds,
        precision_coff::CoffMaterial::resource_declarations(),
    )
}
