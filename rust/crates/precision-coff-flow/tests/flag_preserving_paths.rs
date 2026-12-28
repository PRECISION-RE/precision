//! Predecessor paths cross instructions that write none of the flags a guard reads, and stop at any that do.

use object::SectionIndex;
use precision_coff::{CoffMaterial, CoffSectionOffset};
use precision_coff_flow::{CoffByteMapBound, walk_coff_section};
use precision_decoder_iced_x86::IcedDecoder;
use precision_fixtures::DATA_CHARACTERISTICS;
use precision_pass_host::{PassBudget, PassContext};
use precision_resource_bounds::ResourceBounds;

use precision_fixtures::{FixtureRelocation, FixtureSection, FixtureSymbol, object};

/// Characteristics of the initialized read-only data section.
/// Section number of the text section.
const TEXT_SECTION: i16 = 1;
/// Section number of the data section holding the byte map and the table.
const DATA_SECTION: i16 = 2;
/// Index of the data symbol that the displacements name.
const DATA_SYMBOL: u32 = 1;
/// Index of the text symbol that the table entries name.
const TEXT_SYMBOL: u32 = 0;
/// Section offset of the byte map in the data section.
const BYTE_MAP_START: u32 = 0;
/// Section offset of the dword table in the data section.
const TABLE_START: u32 = 8;
/// Section offset of the first return instruction, which the guard and the entries name.
const RETURN_START: u32 = 0x20;
/// Entries of the dword table the guard admits.
const ENTRIES: u32 = 4;
/// Bytes of one table entry.
const ENTRY_BYTES: u32 = 4;
/// Index bound of the compare; the guard admits `bound + 1` byte indices on the fallthrough.
const GUARD_BOUND: u8 = 3;
/// Encoding of `cmp ecx, imm8`, the immediate follows.
const CMP_ECX_IMM8: [u8; 2] = [0x83, 0xf9];
/// Encoding of `mov dword ptr [esp + 0x58], edx`, which writes no condition flag.
const MOVE_TO_STACK: [u8; 4] = [0x89, 0x54, 0x24, 0x58];
/// Encoding of `add ebx, 0`, which writes the carry and zero flags that the guard reads.
const ADD_ZERO: [u8; 3] = [0x83, 0xc3, 0x00];
/// Encoding of `ja rel8`.
const JA_REL8: u8 = 0x77;
/// Encoding of `movzx eax, byte [ecx + disp32]`, the displacement follows.
const BYTE_LOAD: [u8; 3] = [0x0f, 0xb6, 0x81];
/// Encoding of `jmp dword ptr [eax*4 + disp32]`, the displacement follows.
const DISPATCH: [u8; 3] = [0xff, 0x24, 0x85];
/// Length of the compare and its immediate.
const COMPARE_LENGTH: u32 = 3;
/// Length of the `ja rel8` instruction.
const JA_LENGTH: u32 = 2;
/// Length of the `movzx` instruction before its displacement.
const BYTE_LOAD_OPCODE_LENGTH: u32 = 3;
/// Length of an absolute displacement field.
const DISPLACEMENT_LENGTH: u32 = 4;
/// Length of the `jmp` instruction before its displacement.
const DISPATCH_OPCODE_LENGTH: u32 = 3;
/// Section offset of the byte-load displacement when no bytes lie between the compare and the guard.
const BYTE_LOAD_DISPLACEMENT_BASE: u32 = COMPARE_LENGTH + JA_LENGTH + BYTE_LOAD_OPCODE_LENGTH;
/// Raw near return and padding byte.
const RET: u8 = 0xc3;
const PADDING: u8 = 0x90;

fn context() -> PassContext {
    let bounds = ResourceBounds::default();
    precision_fixtures::checked_pass_context(&bounds, CoffMaterial::resource_declarations())
}

fn pad_to(code: &mut Vec<u8>, length: u32) {
    while u32::try_from(code.len()).unwrap_or_default() < length {
        code.push(PADDING);
    }
}

/// Text: `cmp ecx, 3; between; ja return; movzx eax, byte [ecx+map]; jmp [eax*4+table]`.
fn text_bytes(between: &[u8]) -> Vec<u8> {
    let mut code = Vec::new();
    code.extend_from_slice(&CMP_ECX_IMM8);
    code.push(GUARD_BOUND);
    code.extend_from_slice(between);
    let ja_end = u32::try_from(code.len()).unwrap_or_default() + JA_LENGTH;
    code.push(JA_REL8);
    let displacement = RETURN_START - ja_end;
    code.push(u8::try_from(displacement).unwrap_or_default());
    code.extend_from_slice(&BYTE_LOAD);
    code.extend_from_slice(&BYTE_MAP_START.to_le_bytes());
    code.extend_from_slice(&DISPATCH);
    code.extend_from_slice(&TABLE_START.to_le_bytes());
    pad_to(&mut code, RETURN_START);
    code.extend(std::iter::repeat_n(
        RET,
        usize::try_from(ENTRIES).unwrap_or_default(),
    ));
    code
}

fn data_bytes() -> Vec<u8> {
    let mut data = vec![0, 1, 2, 3];
    while u32::try_from(data.len()).unwrap_or_default() < TABLE_START {
        data.push(PADDING);
    }
    for entry in 0..ENTRIES {
        data.extend_from_slice(&(RETURN_START + entry).to_le_bytes());
    }
    data
}

/// The bound of the byte map that the guarded dispatch reads when `between` lies before its guard.
fn byte_map_bound(between: &[u8]) -> Result<Option<CoffByteMapBound>, Box<dyn std::error::Error>> {
    let shift = u32::try_from(between.len()).unwrap_or_default();
    let text_relocations = vec![
        FixtureRelocation {
            offset: BYTE_LOAD_DISPLACEMENT_BASE + shift,
            typ: object::pe::IMAGE_REL_I386_DIR32.0,
            symbol: DATA_SYMBOL,
        },
        FixtureRelocation {
            offset: BYTE_LOAD_DISPLACEMENT_BASE
                + shift
                + DISPATCH_OPCODE_LENGTH
                + DISPLACEMENT_LENGTH,
            typ: object::pe::IMAGE_REL_I386_DIR32.0,
            symbol: DATA_SYMBOL,
        },
    ];
    let data_relocations = (0..ENTRIES)
        .map(|entry| FixtureRelocation {
            offset: TABLE_START + entry * ENTRY_BYTES,
            typ: object::pe::IMAGE_REL_I386_DIR32.0,
            symbol: TEXT_SYMBOL,
        })
        .collect();
    let bytes = object(
        &[
            FixtureSection {
                name: (*b".text\0\0\0").into(),
                characteristics: precision_fixtures::TEXT_CHARACTERISTICS,
                bytes: text_bytes(between),
                relocations: text_relocations,
            },
            FixtureSection {
                name: (*b".data\0\0\0").into(),
                characteristics: DATA_CHARACTERISTICS,
                bytes: data_bytes(),
                relocations: data_relocations,
            },
        ],
        &[
            FixtureSymbol::ExternalLabel {
                section: TEXT_SECTION,
                value: 0,
            },
            FixtureSymbol::ExternalLabel {
                section: DATA_SECTION,
                value: 0,
            },
        ],
    );
    let ctx = context();
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget)?;
    let flow = walk_coff_section()
        .material(&material)
        .decoder(&IcedDecoder)
        .section(SectionIndex(1))
        .entry(CoffSectionOffset::new(0))
        .budget(&mut budget)
        .call()?;
    Ok(flow.byte_maps.first().map(|map| map.bound))
}

#[test]
fn guard_path_crosses_a_flag_preserving_move_to_bind_the_byte_map()
-> Result<(), Box<dyn std::error::Error>> {
    assert_eq!(
        byte_map_bound(&MOVE_TO_STACK)?,
        Some(CoffByteMapBound::Guard {
            count: u64::from(ENTRIES),
        })
    );
    Ok(())
}

#[test]
fn guard_path_stops_at_an_instruction_that_writes_the_guard_flags()
-> Result<(), Box<dyn std::error::Error>> {
    assert_eq!(
        byte_map_bound(&ADD_ZERO)?,
        Some(CoffByteMapBound::Unbounded)
    );
    Ok(())
}
