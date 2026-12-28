//! Dispatch tables held in another original section: entries followed, open ends refused as unbounded data.

use object::SectionIndex;
use precision_coff::{CoffMaterial, CoffSectionOffset};
use precision_coff_flow::{
    CoffFlowEdgeKind, CoffFlowIssue, CoffRootedTable, CoffTableBound, CoffTableEndKind,
    CoffTableUnresolved, walk_coff_section,
};
use precision_decoder_iced_x86::IcedDecoder;
use precision_fixtures::DATA_CHARACTERISTICS;
use precision_pass_host::{PassBudget, PassContext};
use precision_resource_bounds::ResourceBounds;

use precision_fixtures::{FixtureRelocation, FixtureSection, FixtureSymbol, object};

/// Characteristics of the initialized read-only data section.
/// Section number of the executable section.
const TEXT_SECTION: i16 = 1;
/// Section number of the data section that holds the table.
const DATA_SECTION: i16 = 2;
/// Index of the symbol that names the table in the data section.
const TABLE_SYMBOL: u32 = 1;
/// Index of the symbol that names the text label of the entries.
const LABEL_SYMBOL: u32 = 0;
/// Section offset of the displacement of the dispatch jump.
const DISPATCH_FIELD: u32 = 3;
/// Section offset of the first table entry.
const TABLE_START: u32 = 0;
/// Bytes of the table entries, four absolute fields.
const TABLE_BYTES: usize = 16;
/// Section offset of the label that closes the table after three entries.
const CLOSING_LABEL: u32 = 12;
/// Section offsets of the return instructions that the table entries name.
const TARGETS: [u32; 4] = [0x10, 0x14, 0x18, 0x1c];
/// Section-relative length of the executable section, past the last target.
const TEXT_BYTES: usize = 0x20;
/// Padding byte of the fixtures, never reached.
const PADDING: u8 = 0x90;
/// Raw near return.
const RET: u8 = 0xc3;
/// Encoding of `jmp dword ptr [eax*4 + disp32]`, the displacement follows.
const DISPATCH_PREFIX: [u8; 3] = [0xff, 0x24, 0x85];

fn context() -> PassContext {
    let bounds = ResourceBounds::default();
    precision_fixtures::checked_pass_context(&bounds, CoffMaterial::resource_declarations())
}

fn text_bytes() -> Vec<u8> {
    let mut code = Vec::with_capacity(TEXT_BYTES);
    code.extend_from_slice(&DISPATCH_PREFIX);
    code.extend_from_slice(&TABLE_START.to_le_bytes());
    while code.len() < TEXT_BYTES {
        let at = u32::try_from(code.len()).unwrap_or_default();
        code.push(if TARGETS.contains(&at) { RET } else { PADDING });
    }
    code
}

fn table_bytes() -> Vec<u8> {
    let mut table = Vec::with_capacity(TABLE_BYTES);
    for target in TARGETS {
        table.extend_from_slice(&target.to_le_bytes());
    }
    table
}

/// The dispatch in `.text` names the table in `.data`; `symbols` decides where the table is closed.
fn two_section_object(symbols: &[FixtureSymbol]) -> Vec<u8> {
    let text = FixtureSection {
        name: (*b".text\0\0\0").into(),
        characteristics: precision_fixtures::TEXT_CHARACTERISTICS,
        bytes: text_bytes(),
        relocations: vec![FixtureRelocation {
            offset: DISPATCH_FIELD,
            typ: object::pe::IMAGE_REL_I386_DIR32.0,
            symbol: TABLE_SYMBOL,
        }],
    };
    let entries = (0..TARGETS.len())
        .map(|index| {
            let offset = u32::try_from(index * 4).unwrap_or_default();
            FixtureRelocation {
                offset,
                typ: object::pe::IMAGE_REL_I386_DIR32.0,
                symbol: LABEL_SYMBOL,
            }
        })
        .collect();
    let data = FixtureSection {
        name: (*b".data\0\0\0").into(),
        characteristics: DATA_CHARACTERISTICS,
        bytes: table_bytes(),
        relocations: entries,
    };
    object(&[text, data], symbols)
}

fn label(section: i16, value: u32) -> FixtureSymbol {
    FixtureSymbol::ExternalLabel { section, value }
}

/// What the walk of the text section reports about dispatch tables and their entries.
struct Walked {
    /// Dispatch tables reached by the walk.
    tables: Vec<CoffRootedTable>,
    /// Destinations of the table entry edges, in table order.
    entry_targets: Vec<u64>,
}

fn walk_text_section(bytes: &[u8]) -> Result<Walked, Box<dyn std::error::Error>> {
    let ctx = context();
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(bytes, &mut budget)?;
    let flow = walk_coff_section()
        .material(&material)
        .decoder(&IcedDecoder)
        .section(SectionIndex(1))
        .entry(CoffSectionOffset::new(0))
        .budget(&mut budget)
        .call()?;
    Ok(Walked {
        tables: flow.tables.clone(),
        entry_targets: flow
            .edges
            .iter()
            .filter(|edge| edge.kind == CoffFlowEdgeKind::TableEntry)
            .map(|edge| edge.target)
            .collect(),
    })
}

#[test]
fn table_in_another_section_is_followed_and_closed_by_its_label()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = two_section_object(&[
        label(TEXT_SECTION, 0),
        label(DATA_SECTION, 0),
        label(DATA_SECTION, CLOSING_LABEL),
    ]);

    let walked = walk_text_section(&bytes)?;

    let [table] = walked.tables.as_slice() else {
        return Err("one dispatch table".into());
    };
    assert_eq!(table.segment.section, SectionIndex(2));
    assert_eq!(table.segment.start, CoffSectionOffset::new(TABLE_START));
    assert_eq!(table.segment.end, CoffSectionOffset::new(CLOSING_LABEL));
    assert_eq!(table.segment.end_kind, CoffTableEndKind::Label);
    assert_eq!(table.bound, CoffTableBound::RelocationBoundedOnly);
    assert_eq!(table.conflicts.len(), 0);
    let closed_entries: Vec<u64> = TARGETS[..3].iter().copied().map(u64::from).collect();
    assert_eq!(walked.entry_targets, closed_entries);
    Ok(())
}

#[test]
fn open_ended_table_outside_code_is_an_unbounded_data_table()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = two_section_object(&[label(TEXT_SECTION, 0), label(DATA_SECTION, 0)]);

    let walked = walk_text_section(&bytes)?;

    let [table] = walked.tables.as_slice() else {
        return Err("one dispatch table".into());
    };
    assert_eq!(
        table.segment.end,
        CoffSectionOffset::new(u32::try_from(TABLE_BYTES)?)
    );
    assert_eq!(table.segment.end_kind, CoffTableEndKind::SectionEnd);
    assert!(table.conflicts.contains(&CoffFlowIssue::UnresolvedTable {
        cause: CoffTableUnresolved::UnboundedDataTable,
    }));
    Ok(())
}
