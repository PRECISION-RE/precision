use object::pe::RelocationType;
use precision_fixtures::DEBUG_CHARACTERISTICS;
use precision_fixtures::{
    FixtureRelocation, FixtureSection, FixtureSymbol, object as shared_object,
};

/// Characteristics of the `CodeView` symbol section.
/// Byte length of the executable text section, filled with padding.
const TEXT_BYTES: usize = 64;
/// Padding byte of the text section.
const PADDING: u8 = 0x90;

/// The object with a `CodeView` procedure record of `length` bytes and the given relocations of its symbol section.
///
/// Each symbol is a function-typed external record of `(value, section)`; the first one is the target.
pub(crate) fn object(
    relocations: &[(u32, u32, RelocationType)],
    symbols: &[(u32, i16)],
    addends: (u32, u16),
    length: u32,
) -> Vec<u8> {
    let mut payload = Vec::new();
    for value in [0_u32, 0, 0, length, 0, 0, 0x1000, addends.0] {
        payload.extend_from_slice(&value.to_le_bytes());
    }
    payload.extend_from_slice(&addends.1.to_le_bytes());
    payload.push(0);
    payload.extend_from_slice(b"_native\0");
    let mut records = u16::try_from(payload.len() + 2)
        .unwrap_or(u16::MAX)
        .to_le_bytes()
        .to_vec();
    records.extend_from_slice(&ms_codeview::syms::SymKind::S_GPROC32.0.to_le_bytes());
    records.extend_from_slice(&payload);
    records.extend_from_slice(&2_u16.to_le_bytes());
    records.extend_from_slice(&ms_codeview::syms::SymKind::S_END.0.to_le_bytes());
    let mut debug = 4_u32.to_le_bytes().to_vec();
    debug.extend_from_slice(
        &precision_codeview::CodeViewSubsectionKind::SYMBOLS
            .0
            .to_le_bytes(),
    );
    debug.extend_from_slice(
        &u32::try_from(records.len())
            .unwrap_or(u32::MAX)
            .to_le_bytes(),
    );
    debug.extend_from_slice(&records);
    debug.resize(12 + records.len().next_multiple_of(4), 0);

    let sections = [
        FixtureSection {
            name: (*b".text\0\0\0").into(),
            characteristics: precision_fixtures::TEXT_CHARACTERISTICS,
            bytes: vec![PADDING; TEXT_BYTES],
            relocations: Vec::new(),
        },
        FixtureSection {
            name: (*b".debug$S").into(),
            characteristics: DEBUG_CHARACTERISTICS,
            bytes: debug,
            relocations: relocations
                .iter()
                .map(|&(offset, symbol, typ)| FixtureRelocation {
                    offset,
                    typ: typ.0,
                    symbol,
                })
                .collect(),
        },
    ];
    let symbols: Vec<FixtureSymbol> = symbols
        .iter()
        .map(|&(value, section)| FixtureSymbol::FunctionTyped { section, value })
        .collect();
    shared_object(&sections, &symbols)
}

pub(crate) const LOCATION_RELOCATIONS: [(u32, u32, RelocationType); 2] = [
    (44, 0, object::pe::IMAGE_REL_I386_SECREL),
    (48, 1, object::pe::IMAGE_REL_I386_SECTION),
];
