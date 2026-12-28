//! Byte-index tables: bound by the guard of their load, and checked against the dispatch table they feed.

use object::SectionIndex;
use precision_coff::{CoffMaterial, CoffSectionOffset};
use precision_coff_flow::{
    CoffByteMapBound, CoffFlowIssue, CoffRootedByteMap, CoffRootedFlow, CoffRootedTable,
    walk_coff_section,
};
use precision_decoder_iced_x86::IcedDecoder;
use precision_fixtures::DATA_CHARACTERISTICS;
use precision_pass_host::{PassBudget, PassContext};
use precision_resource_bounds::ResourceBounds;

use precision_fixtures::{FixtureRelocation, FixtureSection, FixtureSymbol, object};

/// Characteristics of the initialized read-only data section.
/// Section number of the executable section.
const TEXT_SECTION: i16 = 1;
/// Section number of the data section that holds the byte map and the table.
const DATA_SECTION: i16 = 2;
/// Index of the symbol that names the data section start.
const DATA_SYMBOL: u32 = 1;
/// Index of the symbol that names the text section start.
const TEXT_SYMBOL: u32 = 0;
/// Section offset of the displacement of the byte-index load.
const BYTE_LOAD_FIELD: u32 = 9;
/// Section offset of the displacement of the dispatch jump.
const DISPATCH_FIELD: u32 = 16;
/// Section offset of the byte map, the first bytes of the data section.
const BYTE_MAP_START: u32 = 0;
/// Section offset of the dword table, which the dispatch displacement names.
const TABLE_START: u32 = 8;
/// Bytes of the byte map: one per index the guard admits.
const BYTE_MAP: [u8; 4] = [0, 1, 2, 3];
/// Section offset of the first return instruction, which the guard and the entries name.
const RETURN_START: u32 = 0x20;
/// Bytes of one table entry.
const ENTRY_BYTES: u32 = 4;
/// Entries of the dword table the byte map matches.
const MATCHING_ENTRIES: u32 = 4;
/// Entries of the dword table in the mismatch fixture.
const SHORT_ENTRIES: u32 = 3;
/// Padding byte of the fixtures, never reached.
const PADDING: u8 = 0x90;
/// Raw near return.
const RET: u8 = 0xc3;
/// Relative displacement of the guard, counted from the end of the guard, reaching the first return.
const GUARD_DISPLACEMENT: u8 = 0x1b;
/// Guard bound, which admits `bound + 1` byte indices on the fallthrough.
const GUARD_BOUND: u8 = 3;
/// Encoding of `cmp ecx, imm8`.
const CMP_ECX_IMM8: [u8; 2] = [0x83, 0xf9];
/// Encoding of `ja rel8`.
const JA_REL8: u8 = 0x77;
/// Encoding of `movzx eax, byte [ecx*1 + disp32]`, the displacement follows.
const BYTE_LOAD: [u8; 4] = [0x0f, 0xb6, 0x04, 0x0d];
/// Encoding of `jmp dword ptr [eax*4 + disp32]`, the displacement follows.
const DISPATCH: [u8; 3] = [0xff, 0x24, 0x85];

fn context() -> PassContext {
    let bounds = ResourceBounds::default();
    precision_fixtures::checked_pass_context(&bounds, CoffMaterial::resource_declarations())
}

fn label(section: i16, value: u32) -> FixtureSymbol {
    FixtureSymbol::ExternalLabel { section, value }
}

fn pad_to(code: &mut Vec<u8>, length: u32) {
    while u32::try_from(code.len()).unwrap_or_default() < length {
        code.push(PADDING);
    }
}

/// `cmp ecx, 3; ja return; movzx eax, byte [ecx + byte map]; jmp [eax*4 + table]; pad; returns`.
fn text_bytes() -> Vec<u8> {
    let mut code = Vec::new();
    code.extend_from_slice(&CMP_ECX_IMM8);
    code.push(GUARD_BOUND);
    code.push(JA_REL8);
    code.push(GUARD_DISPLACEMENT);
    code.extend_from_slice(&BYTE_LOAD);
    code.extend_from_slice(&BYTE_MAP_START.to_le_bytes());
    code.extend_from_slice(&DISPATCH);
    code.extend_from_slice(&TABLE_START.to_le_bytes());
    pad_to(&mut code, RETURN_START);
    code.extend(std::iter::repeat_n(
        RET,
        usize::try_from(MATCHING_ENTRIES).unwrap_or_default(),
    ));
    code
}

/// The byte map, then a dword table of `entries` return addresses from `TABLE_START`.
fn data_bytes(entries: u32) -> Vec<u8> {
    let mut data = BYTE_MAP.to_vec();
    pad_to(&mut data, TABLE_START);
    for entry in 0..entries {
        let target = RETURN_START + entry;
        data.extend_from_slice(&target.to_le_bytes());
    }
    data
}

fn byte_map_object(entries: u32) -> Vec<u8> {
    let text = FixtureSection {
        name: (*b".text\0\0\0").into(),
        characteristics: precision_fixtures::TEXT_CHARACTERISTICS,
        bytes: text_bytes(),
        relocations: vec![
            FixtureRelocation {
                offset: BYTE_LOAD_FIELD,
                typ: object::pe::IMAGE_REL_I386_DIR32.0,
                symbol: DATA_SYMBOL,
            },
            FixtureRelocation {
                offset: DISPATCH_FIELD,
                typ: object::pe::IMAGE_REL_I386_DIR32.0,
                symbol: DATA_SYMBOL,
            },
        ],
    };
    let data = FixtureSection {
        name: (*b".data\0\0\0").into(),
        characteristics: DATA_CHARACTERISTICS,
        bytes: data_bytes(entries),
        relocations: (0..entries)
            .map(|entry| FixtureRelocation {
                offset: TABLE_START + entry * ENTRY_BYTES,
                typ: object::pe::IMAGE_REL_I386_DIR32.0,
                symbol: TEXT_SYMBOL,
            })
            .collect(),
    };
    object(
        &[text, data],
        &[label(TEXT_SECTION, 0), label(DATA_SECTION, 0)],
    )
}

struct Walked {
    byte_maps: Vec<CoffRootedByteMap>,
    tables: Vec<CoffRootedTable>,
}

fn walk_text_section(bytes: &[u8]) -> Result<Walked, Box<dyn std::error::Error>> {
    let ctx = context();
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(bytes, &mut budget)?;
    let flow: CoffRootedFlow<'_, '_, '_> = walk_coff_section()
        .material(&material)
        .decoder(&IcedDecoder)
        .section(SectionIndex(1))
        .entry(CoffSectionOffset::new(0))
        .budget(&mut budget)
        .call()?;
    Ok(Walked {
        byte_maps: flow.byte_maps.clone(),
        tables: flow.tables.clone(),
    })
}

#[test]
fn guarded_byte_map_is_bound_and_matches_the_dispatch_it_feeds()
-> Result<(), Box<dyn std::error::Error>> {
    let walked = walk_text_section(&byte_map_object(MATCHING_ENTRIES))?;

    let [map] = walked.byte_maps.as_slice() else {
        return Err("one byte map".into());
    };
    assert_eq!(map.section, SectionIndex(2));
    assert_eq!(map.start, CoffSectionOffset::new(BYTE_MAP_START));
    assert_eq!(
        map.bound,
        CoffByteMapBound::Guard {
            count: u64::from(GUARD_BOUND) + 1,
        }
    );
    assert_eq!(map.conflicts.len(), 0);
    let [table] = walked.tables.as_slice() else {
        return Err("one dispatch table".into());
    };
    assert_eq!(table.segment.entry_count(), MATCHING_ENTRIES);
    Ok(())
}

#[test]
fn byte_map_largest_value_must_match_the_entries_it_indexes()
-> Result<(), Box<dyn std::error::Error>> {
    let walked = walk_text_section(&byte_map_object(SHORT_ENTRIES))?;

    let [map] = walked.byte_maps.as_slice() else {
        return Err("one byte map".into());
    };
    let largest_plus_one = u64::from(BYTE_MAP[3]) + 1;
    assert!(
        map.conflicts
            .contains(&CoffFlowIssue::ByteMapEntryMismatch {
                max_plus_one: largest_plus_one,
                entries: u64::from(SHORT_ENTRIES),
            })
    );
    Ok(())
}
