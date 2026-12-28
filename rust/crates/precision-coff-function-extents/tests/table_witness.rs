//! Witness of a dispatch table: every slot, displacement and destination is a relation of the extent.

#[path = "support/pass_context.rs"]
mod pass_context;
use pass_context::context;
use precision_coff::CoffMaterial;
use precision_coff_function_extents::{
    CoffExtentVerdict, CoffExtentWitness, CoffFunctionExtent, CoffObjectOrigin,
    CoffWitnessDestination, CoffWitnessField, CoffWitnessRelation, CoffWitnessSpot,
    qualify_function_extents,
};
use precision_decoder_iced_x86::IcedDecoder;
use precision_fixtures::DATA_CHARACTERISTICS;
use precision_pass_host::PassBudget;

use precision_fixtures::{FixtureRelocation, FixtureSection, FixtureSymbol, object, pad_to};

/// Section number of the text section.
const TEXT_SECTION: i16 = 1;
/// Encoding of `jmp dword ptr [eax*4 + disp32]`, the displacement follows.
const DISPATCH_PREFIX: [u8; 3] = [0xff, 0x24, 0x85];
/// Section offset of the displacement field of the dispatch jump.
const DISPLACEMENT_FIELD: u32 = 3;
/// Section offset of the table, which the displacement names.
const TABLE_START: u32 = 8;
/// Section offsets of the two table entries, each a four-byte absolute field.
const ENTRY_FIELDS: [u32; 2] = [8, 12];
/// Section offsets of the return instructions that the table entries name.
const RETURN_OFFSETS: [u32; 2] = [24, 28];
/// Section offset of a label whose value plus a stored addend reaches the first return.
const SPLIT_LABEL_OFFSET: u32 = 16;
/// Stored addend that carries the first return through the split label.
const SPLIT_ADDEND: u32 = 8;
/// Size of the text section of every fixture.
const TEXT_BYTES: usize = 32;
/// Padding byte of the fixtures, never reached.
const PADDING: u8 = 0x90;
/// Raw near return.
const RET: u8 = 0xc3;
/// Declared size of the root, its whole section.
const DECLARED_SIZE: u32 = 32;
/// Primary symbol indices of the fixture symbols, counting the auxiliary record of the root.
const FIRST_RETURN_SYMBOL: u32 = 2;
const SECOND_RETURN_SYMBOL: u32 = 3;
const SPLIT_LABEL_SYMBOL: u32 = 4;

/// The text bytes: the dispatch jump to the table, the table entries as stored addends, and two returns.
fn code(first_addend: u32, second_addend: u32) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(TEXT_BYTES);
    bytes.extend_from_slice(&DISPATCH_PREFIX);
    bytes.extend_from_slice(&TABLE_START.to_le_bytes());
    bytes.push(PADDING);
    bytes.extend_from_slice(&first_addend.to_le_bytes());
    bytes.extend_from_slice(&second_addend.to_le_bytes());
    for offset in RETURN_OFFSETS {
        pad_to(&mut bytes, offset as usize, PADDING);
        bytes.push(RET);
    }
    pad_to(&mut bytes, TEXT_BYTES, PADDING);
    bytes
}

/// One object whose dispatch table names the given symbols for its two entries, each with its stored addend.
fn table_object(entries: [(u32, u32); 2]) -> Vec<u8> {
    let [(first_symbol, first_addend), (second_symbol, second_addend)] = entries;
    let text = FixtureSection {
        name: (*b".text\0\0\0").into(),
        characteristics: precision_fixtures::TEXT_CHARACTERISTICS,
        bytes: code(first_addend, second_addend),
        relocations: vec![
            FixtureRelocation {
                offset: DISPLACEMENT_FIELD,
                typ: object::pe::IMAGE_REL_I386_DIR32.0,
                symbol: 0,
            },
            FixtureRelocation {
                offset: ENTRY_FIELDS[0],
                typ: object::pe::IMAGE_REL_I386_DIR32.0,
                symbol: first_symbol,
            },
            FixtureRelocation {
                offset: ENTRY_FIELDS[1],
                typ: object::pe::IMAGE_REL_I386_DIR32.0,
                symbol: second_symbol,
            },
        ],
    };
    let symbols = [
        FixtureSymbol::FunctionWithAuxiliary {
            section: TEXT_SECTION,
            value: 0,
            size: DECLARED_SIZE,
        },
        FixtureSymbol::Label {
            section: TEXT_SECTION,
            value: RETURN_OFFSETS[0],
        },
        FixtureSymbol::Label {
            section: TEXT_SECTION,
            value: RETURN_OFFSETS[1],
        },
        FixtureSymbol::Label {
            section: TEXT_SECTION,
            value: SPLIT_LABEL_OFFSET,
        },
    ];
    object(&[text], &symbols)
}

/// The witness of the one declared root of the object.
fn witness_of(bytes: &[u8]) -> Result<CoffExtentWitness, Box<dyn std::error::Error>> {
    let ctx = context();
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(bytes, &mut budget)?;
    let extents: Vec<CoffFunctionExtent> = qualify_function_extents(
        &material,
        &IcedDecoder,
        &CoffObjectOrigin::Standalone,
        &mut budget,
    )?
    .extents;
    let [extent] = extents.as_slice() else {
        return Err("one declared root".into());
    };
    if !matches!(extent.verdict, CoffExtentVerdict::Qualified { .. }) {
        return Err("the declared root is a qualified dispatch table".into());
    }
    Ok(extent.witness.clone())
}

/// The relocated table slots that the witness lists, in order.
fn slots(witness: &CoffExtentWitness) -> Vec<CoffWitnessField> {
    witness
        .relations
        .iter()
        .filter_map(|relation| match relation {
            CoffWitnessRelation::TableSlot { slot, .. } => Some(*slot),
            _ => None,
        })
        .collect()
}

#[test]
fn every_table_slot_is_a_relation_with_its_field_type_addend_and_destination()
-> Result<(), Box<dyn std::error::Error>> {
    let witness = witness_of(&table_object([
        (FIRST_RETURN_SYMBOL, 0),
        (SECOND_RETURN_SYMBOL, 0),
    ]))?;

    let [first, second]: [CoffWitnessField; 2] = slots(&witness).as_slice().try_into()?;
    assert_eq!(
        first.place,
        CoffWitnessSpot::FromEntry(i64::from(ENTRY_FIELDS[0]))
    );
    assert_eq!(first.relocation_type, object::pe::IMAGE_REL_I386_DIR32);
    assert_eq!(first.stored, Some(0));
    assert_eq!(
        first.destination,
        CoffWitnessDestination::Spot(CoffWitnessSpot::FromEntry(i64::from(RETURN_OFFSETS[0])))
    );
    assert_eq!(
        second.destination,
        CoffWitnessDestination::Spot(CoffWitnessSpot::FromEntry(i64::from(RETURN_OFFSETS[1])))
    );
    Ok(())
}

#[test]
fn the_dispatch_displacement_names_its_table_as_a_relation()
-> Result<(), Box<dyn std::error::Error>> {
    let witness = witness_of(&table_object([
        (FIRST_RETURN_SYMBOL, 0),
        (SECOND_RETURN_SYMBOL, 0),
    ]))?;

    let displacement = witness
        .relations
        .iter()
        .find_map(|relation| match relation {
            CoffWitnessRelation::DispatchDisplacement { field, .. } => Some(*field),
            _ => None,
        });
    assert_eq!(
        displacement,
        Some(CoffWitnessField {
            place: CoffWitnessSpot::FromEntry(i64::from(DISPLACEMENT_FIELD)),
            relocation_type: object::pe::IMAGE_REL_I386_DIR32,
            stored: Some(TABLE_START),
            destination: CoffWitnessDestination::Spot(CoffWitnessSpot::FromEntry(i64::from(
                TABLE_START
            ))),
        })
    );
    Ok(())
}

#[test]
fn swapping_two_table_targets_changes_the_witness() -> Result<(), Box<dyn std::error::Error>> {
    let original = witness_of(&table_object([
        (FIRST_RETURN_SYMBOL, 0),
        (SECOND_RETURN_SYMBOL, 0),
    ]))?;
    let swapped = witness_of(&table_object([
        (SECOND_RETURN_SYMBOL, 0),
        (FIRST_RETURN_SYMBOL, 0),
    ]))?;

    let [original_first, original_second]: [CoffWitnessField; 2] =
        slots(&original).as_slice().try_into()?;
    let [swapped_first, swapped_second]: [CoffWitnessField; 2] =
        slots(&swapped).as_slice().try_into()?;
    assert_eq!(original_first.destination, swapped_second.destination);
    assert_eq!(original_second.destination, swapped_first.destination);
    assert_ne!(original.relations, swapped.relations);
    Ok(())
}

#[test]
fn the_same_destination_reached_through_another_split_changes_the_witness()
-> Result<(), Box<dyn std::error::Error>> {
    let direct = witness_of(&table_object([
        (FIRST_RETURN_SYMBOL, 0),
        (SECOND_RETURN_SYMBOL, 0),
    ]))?;
    let split = witness_of(&table_object([
        (SPLIT_LABEL_SYMBOL, SPLIT_ADDEND),
        (SECOND_RETURN_SYMBOL, 0),
    ]))?;

    let [direct_first, direct_second]: [CoffWitnessField; 2] =
        slots(&direct).as_slice().try_into()?;
    let [split_first, split_second]: [CoffWitnessField; 2] = slots(&split).as_slice().try_into()?;
    assert_eq!(split_first.destination, direct_first.destination);
    assert_ne!(split_first.stored, direct_first.stored);
    assert_eq!(split_second, direct_second);
    assert_ne!(direct.relations, split.relations);
    Ok(())
}

/// Section number of the data section in the two-section fixtures.
const DATA_SECTION: i16 = 2;
/// Encoding of `movzx eax, byte ptr [ecx + disp32]`, the displacement follows.
const BYTE_LOAD_PREFIX: [u8; 3] = [0x0f, 0xb6, 0x81];
/// Section offset of the displacement field of the byte-index load.
const BYTE_LOAD_FIELD: u32 = 3;
/// Primary symbol index of the data section definition in the byte-index fixture.
const BYTE_TABLE_SYMBOL: u32 = 2;
/// Primary symbol index of the data section definition in the cross-section fixture.
const CROSS_SECTION_SYMBOL: u32 = 4;

/// The text section that dispatches through a data table, followed by the data table of two returns.
fn cross_section_object() -> Vec<u8> {
    let mut text = DISPATCH_PREFIX.to_vec();
    text.extend_from_slice(&ENTRY_FIELDS[0].to_le_bytes());
    for offset in RETURN_OFFSETS {
        pad_to(&mut text, offset as usize, PADDING);
        text.push(RET);
    }
    pad_to(&mut text, TEXT_BYTES, PADDING);
    let data = FixtureSection {
        name: (*b".rdata\0\0").into(),
        characteristics: DATA_CHARACTERISTICS,
        bytes: vec![0; ENTRY_FIELDS[1] as usize + 4],
        relocations: vec![
            FixtureRelocation {
                offset: ENTRY_FIELDS[0],
                typ: object::pe::IMAGE_REL_I386_DIR32.0,
                symbol: FIRST_RETURN_SYMBOL,
            },
            FixtureRelocation {
                offset: ENTRY_FIELDS[1],
                typ: object::pe::IMAGE_REL_I386_DIR32.0,
                symbol: SECOND_RETURN_SYMBOL,
            },
        ],
    };
    let text_section = FixtureSection {
        name: (*b".text\0\0\0").into(),
        characteristics: precision_fixtures::TEXT_CHARACTERISTICS,
        bytes: text,
        relocations: vec![FixtureRelocation {
            offset: DISPLACEMENT_FIELD,
            typ: object::pe::IMAGE_REL_I386_DIR32.0,
            symbol: CROSS_SECTION_SYMBOL,
        }],
    };
    let symbols = [
        FixtureSymbol::FunctionWithAuxiliary {
            section: TEXT_SECTION,
            value: 0,
            size: DECLARED_SIZE,
        },
        FixtureSymbol::Label {
            section: TEXT_SECTION,
            value: RETURN_OFFSETS[0],
        },
        FixtureSymbol::Label {
            section: TEXT_SECTION,
            value: RETURN_OFFSETS[1],
        },
        FixtureSymbol::SectionDefinition {
            section: DATA_SECTION,
            association: None,
        },
    ];
    object(&[text_section, data], &symbols)
}

/// The text section that loads a byte index from a data table, with its byte-index load at offset zero.
fn byte_load_object() -> Vec<u8> {
    let mut text = BYTE_LOAD_PREFIX.to_vec();
    text.extend_from_slice(&0u32.to_le_bytes());
    text.push(RET);
    pad_to(&mut text, TEXT_BYTES, PADDING);
    let text_section = FixtureSection {
        name: (*b".text\0\0\0").into(),
        characteristics: precision_fixtures::TEXT_CHARACTERISTICS,
        bytes: text,
        relocations: vec![FixtureRelocation {
            offset: BYTE_LOAD_FIELD,
            typ: object::pe::IMAGE_REL_I386_DIR32.0,
            symbol: BYTE_TABLE_SYMBOL,
        }],
    };
    let data = FixtureSection {
        name: (*b".rdata\0\0").into(),
        characteristics: DATA_CHARACTERISTICS,
        bytes: vec![0; ENTRY_FIELDS[1] as usize + 4],
        relocations: Vec::new(),
    };
    let symbols = [
        FixtureSymbol::FunctionWithAuxiliary {
            section: TEXT_SECTION,
            value: 0,
            size: DECLARED_SIZE,
        },
        FixtureSymbol::SectionDefinition {
            section: DATA_SECTION,
            association: None,
        },
    ];
    object(&[text_section, data], &symbols)
}

#[test]
fn a_table_in_another_section_is_listed_at_its_section_and_offset()
-> Result<(), Box<dyn std::error::Error>> {
    let witness = witness_of(&cross_section_object())?;

    let [first, second]: [CoffWitnessField; 2] = slots(&witness).as_slice().try_into()?;
    let in_data = |offset: u32| CoffWitnessSpot::InSection {
        section: object::SectionIndex(DATA_SECTION as usize),
        offset: precision_coff::CoffSectionOffset::new(offset),
    };
    assert_eq!(first.place, in_data(ENTRY_FIELDS[0]));
    assert_eq!(second.place, in_data(ENTRY_FIELDS[1]));
    assert_eq!(
        first.destination,
        CoffWitnessDestination::Spot(CoffWitnessSpot::FromEntry(i64::from(RETURN_OFFSETS[0])))
    );
    Ok(())
}

#[test]
fn a_byte_index_load_names_its_byte_table_as_a_relation() -> Result<(), Box<dyn std::error::Error>>
{
    let witness = witness_of(&byte_load_object())?;

    let byte_map = witness
        .relations
        .iter()
        .find_map(|relation| match relation {
            CoffWitnessRelation::ByteMapDisplacement { load, field } => Some((*load, *field)),
            _ => None,
        });
    assert_eq!(
        byte_map,
        Some((
            CoffWitnessSpot::FromEntry(0),
            CoffWitnessField {
                place: CoffWitnessSpot::FromEntry(i64::from(BYTE_LOAD_FIELD)),
                relocation_type: object::pe::IMAGE_REL_I386_DIR32,
                stored: Some(0),
                destination: CoffWitnessDestination::Spot(CoffWitnessSpot::InSection {
                    section: object::SectionIndex(DATA_SECTION as usize),
                    offset: precision_coff::CoffSectionOffset::new(0),
                }),
            },
        ))
    );
    Ok(())
}
