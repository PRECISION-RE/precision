//! Table layout labels exclude the section definition symbol, which is an auxiliary record, not a label.

use object::SectionIndex;
use precision_coff::{CoffMaterial, CoffSectionOffset};
use precision_coff_flow::{CoffTableLayout, CoffTableStartKind};
use precision_pass_host::{PassBudget, PassContext};
use precision_resource_bounds::ResourceBounds;

/// Bytes of the COFF file header.
const FILE_HEADER_BYTES: u32 = 20;
/// Bytes of one section header.
const SECTION_HEADER_BYTES: u32 = 40;
/// Bytes of one relocation table record.
const RELOCATION_BYTES: u32 = 10;
/// Number of relocation records, one per absolute field of the section.
const RELOCATION_COUNT: u16 = 3;
/// Number of symbol table entries: the primary section definition and its one auxiliary record.
const SYMBOL_COUNT: u32 = 2;
/// Bytes of the string table length field, which is the whole string table here.
const STRING_TABLE_BYTES: u32 = 4;
/// Bytes of the selection and reserved fields that end a section auxiliary record.
const SECTION_SELECTION_BYTES: usize = 4;
/// Section number of the only section.
const TEXT_SECTION: i16 = 1;
/// Bytes of the section: three absolute address fields.
const CODE_BYTES: u32 = 12;
/// Section offset of the section definition symbol, placed inside the run so that a label would split it.
const DEFINITION_OFFSET: u32 = 4;
/// Section offset of the field that anchors the table.
const ANCHOR_FIELD: u32 = 8;
/// Section offset where the run starts, unaffected by the definition symbol.
const RUN_START: u32 = 0;
/// Number of absolute fields in the run.
const RUN_ENTRIES: u32 = 3;
/// Raw storage class of a section definition.
const STATIC_CLASS: u8 = 3;
/// Auxiliary record count of the section definition symbol.
const DEFINITION_AUXILIARIES: u8 = 1;

fn context() -> PassContext {
    let bounds = ResourceBounds::default();
    precision_fixtures::checked_pass_context(&bounds, CoffMaterial::resource_declarations())
}

/// One text section of three absolute fields, with a section definition at its middle field.
fn object() -> Vec<u8> {
    let code = vec![0_u8; usize::try_from(CODE_BYTES).unwrap_or_default()];
    let fields = [0, DEFINITION_OFFSET, ANCHOR_FIELD];
    let section_data = FILE_HEADER_BYTES + SECTION_HEADER_BYTES;
    let relocation_pointer = section_data + CODE_BYTES;
    let symbol_pointer = relocation_pointer + RELOCATION_BYTES * u32::from(RELOCATION_COUNT);
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&object::pe::IMAGE_FILE_MACHINE_I386.0.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.extend_from_slice(&symbol_pointer.to_le_bytes());
    bytes.extend_from_slice(&SYMBOL_COUNT.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(b".text\0\0\0");
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.extend_from_slice(&CODE_BYTES.to_le_bytes());
    bytes.extend_from_slice(&section_data.to_le_bytes());
    bytes.extend_from_slice(&relocation_pointer.to_le_bytes());
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.extend_from_slice(&RELOCATION_COUNT.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&precision_fixtures::TEXT_CHARACTERISTICS.to_le_bytes());
    bytes.extend_from_slice(&code);
    for field in fields {
        bytes.extend_from_slice(&field.to_le_bytes());
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes.extend_from_slice(&object::pe::IMAGE_REL_I386_DIR32.0.to_le_bytes());
    }
    bytes.extend_from_slice(b".text\0\0\0");
    bytes.extend_from_slice(&DEFINITION_OFFSET.to_le_bytes());
    bytes.extend_from_slice(&TEXT_SECTION.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&[STATIC_CLASS, DEFINITION_AUXILIARIES]);
    bytes.extend_from_slice(&CODE_BYTES.to_le_bytes());
    bytes.extend_from_slice(&RELOCATION_COUNT.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.extend_from_slice(&TEXT_SECTION.to_le_bytes());
    bytes.extend_from_slice(&[0; SECTION_SELECTION_BYTES]);
    bytes.extend_from_slice(&STRING_TABLE_BYTES.to_le_bytes());
    bytes
}

#[test]
fn section_definition_symbol_is_not_a_label_and_does_not_split_the_run()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = object();
    let ctx = context();
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget)?;

    let layout = CoffTableLayout::read(&material, SectionIndex(1), &mut budget)?;
    let segment = layout.segment(CoffSectionOffset::new(ANCHOR_FIELD), None)?;

    assert_eq!(segment.start, CoffSectionOffset::new(RUN_START));
    assert_eq!(segment.entry_count(), RUN_ENTRIES);
    assert_eq!(segment.start_kind, CoffTableStartKind::DestinationField);
    Ok(())
}
