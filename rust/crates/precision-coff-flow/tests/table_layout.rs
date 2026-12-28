//! Table layouts read from one original section: DIR32 fields, foreign four-byte fields and labels.

use object::SectionIndex;
use precision_coff::{CoffMaterial, CoffRelocationIndex, CoffSectionOffset};
use precision_coff_flow::{
    CoffFlowError, CoffTableEndKind, CoffTableLayout, CoffTableStartKind, CoffTableUnresolved,
};
use precision_pass_host::PassBudget;
use precision_resource_bounds::ResourceBounds;

mod support;

use support::{context, object, object_with_symbol};

/// Section-relative offset of a field that holds an absolute address.
const DIR32_FIELD: u32 = 0;
/// Section-relative offset of a second absolute address field, the one a label names.
const LABEL_FIELD: u32 = 4;
/// Section-relative offset of a four-byte field of another relocation type.
const FOREIGN_FIELD: u32 = 8;
/// Bytes of the executable section, enough for the three fields above.
const CODE_BYTES: usize = 16;
/// Section number of the executable section in the fixtures.
const TEXT_SECTION: i16 = 1;
/// Section number of the data section in the fixtures.
const DATA_SECTION: i16 = 2;

fn offset(value: u32) -> CoffSectionOffset {
    CoffSectionOffset::new(value)
}

#[test]
fn layout_holds_dir32_fields_and_labels_and_foreign_fields_bound_runs() {
    let code = [0_u8; CODE_BYTES];
    let relocations = [
        (DIR32_FIELD, object::pe::IMAGE_REL_I386_DIR32.0),
        (LABEL_FIELD, object::pe::IMAGE_REL_I386_DIR32.0),
        (FOREIGN_FIELD, object::pe::IMAGE_REL_I386_REL32.0),
    ];
    let bytes = object_with_symbol(&code, &relocations, None, TEXT_SECTION, LABEL_FIELD);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();

    let layout = CoffTableLayout::read(&material, SectionIndex(1), &mut budget).unwrap();

    let from_start = layout.segment(offset(DIR32_FIELD), None).unwrap();
    assert_eq!(from_start.start, offset(DIR32_FIELD));
    assert_eq!(from_start.end, offset(LABEL_FIELD));
    assert_eq!(from_start.entry_count(), 1);
    assert_eq!(from_start.end_kind, CoffTableEndKind::Label);

    let from_label = layout.segment(offset(LABEL_FIELD), None).unwrap();
    assert_eq!(from_label.start, offset(LABEL_FIELD));
    assert_eq!(from_label.end, offset(FOREIGN_FIELD));
    assert_eq!(from_label.start_kind, CoffTableStartKind::DestinationField);
    assert_eq!(from_label.end_kind, CoffTableEndKind::ForeignField);
}

#[test]
fn relocations_of_another_section_are_not_in_this_layout() {
    let code = [0_u8; CODE_BYTES];
    let data = [0_u8; CODE_BYTES];
    let bytes = object_with_symbol(
        &code,
        &[(DIR32_FIELD, object::pe::IMAGE_REL_I386_DIR32.0)],
        Some(&data),
        DATA_SECTION,
        LABEL_FIELD,
    );
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();

    let data_layout = CoffTableLayout::read(&material, SectionIndex(2), &mut budget).unwrap();

    assert_eq!(
        data_layout.segment(offset(DIR32_FIELD), None),
        Err(CoffTableUnresolved::NoFieldAtDestination)
    );
}

#[test]
fn a_missing_section_is_a_typed_refusal() {
    let bytes = object(&[0x90; CODE_BYTES], &[]);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();

    let refusal = CoffTableLayout::read(&material, SectionIndex(2), &mut budget);

    assert!(matches!(refusal, Err(CoffFlowError::Source(_))));
}

#[test]
fn every_entry_slot_is_the_dir32_record_the_relocation_index_holds_for_its_field()
-> Result<(), Box<dyn std::error::Error>> {
    let code = [0_u8; CODE_BYTES];
    let relocations = [
        (DIR32_FIELD, object::pe::IMAGE_REL_I386_DIR32.0),
        (LABEL_FIELD, object::pe::IMAGE_REL_I386_DIR32.0),
        (FOREIGN_FIELD, object::pe::IMAGE_REL_I386_REL32.0),
    ];
    let bytes = object(&code, &relocations);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget)?;
    let layout = CoffTableLayout::read(&material, SectionIndex(1), &mut budget)?;
    let segment = layout.segment(offset(DIR32_FIELD), None)?;
    let records = material.section_relocations(SectionIndex(1), &mut budget)?;
    let index = CoffRelocationIndex::new(&records);

    let entries = layout.entry_records(&segment);

    let fields: Vec<u32> = entries
        .iter()
        .map(|entry| entry.field_offset().get())
        .collect();
    assert_eq!(fields, [DIR32_FIELD, LABEL_FIELD]);
    for entry in &entries {
        let indexed = index
            .at(u64::from(entry.field_offset().get()))
            .iter()
            .find(|record| record.relocation_type() == object::pe::IMAGE_REL_I386_DIR32)
            .ok_or("the relocation index holds a DIR32 record for every entry slot")?;
        assert_eq!(entry.ordinal, indexed.ordinal);
        assert_eq!(entry.file_offset, indexed.file_offset);
    }
    Ok(())
}
