//! Complete original section auxiliaries, raw selection and ordinary/big association domains.

use object::{LittleEndian, SymbolIndex, pe};
use precision_coff::{CoffMaterial, CoffReadError, CoffSectionIndex};
use precision_pass_host::{PassBudget, PassContext};
use precision_resource_bounds::ResourceBounds;

fn context(bounds: ResourceBounds) -> PassContext {
    precision_fixtures::checked_pass_context(&bounds, CoffMaterial::resource_declarations())
}

fn auxiliary(selection: u8) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&u32::MAX.to_le_bytes());
    bytes.extend_from_slice(&0x8001_u16.to_le_bytes());
    bytes.extend_from_slice(&0x8002_u16.to_le_bytes());
    bytes.extend_from_slice(&0x8000_0003_u32.to_le_bytes());
    bytes.extend_from_slice(&0x8004_u16.to_le_bytes());
    bytes.extend_from_slice(&[selection, 0xa5]);
    bytes.extend_from_slice(&0x8006_u16.to_le_bytes());
    bytes
}

fn ordinary(auxiliaries: u8, selection: u8) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&pe::IMAGE_FILE_MACHINE_I386.0.to_le_bytes());
    bytes.extend_from_slice(&[0; 6]);
    bytes.extend_from_slice(&20_u32.to_le_bytes());
    bytes.extend_from_slice(&(1 + u32::from(auxiliaries)).to_le_bytes());
    bytes.extend_from_slice(&[0; 4]);
    bytes.extend_from_slice(b".text\0\0\0");
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.extend_from_slice(&1_i16.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&[pe::IMAGE_SYM_CLASS_STATIC.0, auxiliaries]);
    for _ in 0..auxiliaries {
        bytes.extend_from_slice(&auxiliary(selection));
    }
    bytes.extend_from_slice(&4_u32.to_le_bytes());
    bytes
}

fn big() -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&u16::MAX.to_le_bytes());
    bytes.extend_from_slice(&2_u16.to_le_bytes());
    bytes.extend_from_slice(&pe::IMAGE_FILE_MACHINE_I386.0.to_le_bytes());
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.extend_from_slice(&pe::ANON_OBJECT_HEADER_BIGOBJ_CLASS_ID.0);
    bytes.extend_from_slice(&[0; 20]);
    bytes.extend_from_slice(&56_u32.to_le_bytes());
    bytes.extend_from_slice(&2_u32.to_le_bytes());
    bytes.extend_from_slice(b".large\0\0");
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.extend_from_slice(&0x1_0001_i32.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&[pe::IMAGE_SYM_CLASS_STATIC.0, 1]);
    bytes.extend_from_slice(&auxiliary(pe::IMAGE_COMDAT_SELECT_ASSOCIATIVE.0));
    bytes.extend_from_slice(&[0xa7, 0xa8]);
    bytes.extend_from_slice(&4_u32.to_le_bytes());
    bytes
}

#[test]
fn complete_native_fields_and_unknown_selection_remain_original()
-> Result<(), Box<dyn std::error::Error>> {
    for selection in [0, pe::IMAGE_COMDAT_SELECT_ANY.0, 0xff] {
        let bytes = ordinary(1, selection);
        let ctx = context(ResourceBounds::default());
        let mut budget = PassBudget::new(&ctx);
        let material = CoffMaterial::parse(&bytes, &mut budget)?;
        let definition = material
            .section_definition(SymbolIndex(0), &mut budget)?
            .ok_or("missing definition")?;
        let aux = definition.auxiliary();
        assert_eq!(definition.length().get(), u64::from(u32::MAX));
        assert_eq!(aux.number_of_relocations.get(LittleEndian), 0x8001);
        assert_eq!(aux.number_of_linenumbers.get(LittleEndian), 0x8002);
        assert_eq!(aux.check_sum.get(LittleEndian), 0x8000_0003);
        assert_eq!(aux.number.get(LittleEndian), 0x8004);
        assert_eq!(aux.selection.0, selection);
        assert_eq!(aux.reserved, 0xa5);
        assert_eq!(aux.high_number.get(LittleEndian), 0x8006);
        assert_eq!(definition.association(), None);
        assert_eq!(
            definition.original().auxiliary_records,
            object::bytes_of(aux)
        );
        assert_eq!(definition.original().file_offset.get(), 20);
    }
    Ok(())
}

#[test]
fn association_interpretation_preserves_ordinary_high_word_and_big_padding()
-> Result<(), Box<dyn std::error::Error>> {
    for (bytes, expected, record_length) in [
        (
            ordinary(1, pe::IMAGE_COMDAT_SELECT_ASSOCIATIVE.0),
            0x8004,
            18,
        ),
        (big(), 0x8006_8004, 20),
    ] {
        let ctx = context(ResourceBounds::default());
        let mut budget = PassBudget::new(&ctx);
        let material = CoffMaterial::parse(&bytes, &mut budget)?;
        let definition = material
            .section_definition(SymbolIndex(0), &mut budget)?
            .ok_or("missing definition")?;
        assert_eq!(
            definition.association(),
            Some(CoffSectionIndex::new(expected))
        );
        assert_eq!(definition.original().raw_record.len(), record_length);
        assert_eq!(definition.original().auxiliary_records.len(), record_length);
        assert_eq!(definition.auxiliary().high_number.get(LittleEndian), 0x8006);
        if record_length == 20 {
            assert_eq!(
                definition.original().auxiliary_records.get(18..),
                Some(&[0xa7, 0xa8][..])
            );
        }
    }
    let mut bytes = ordinary(1, pe::IMAGE_COMDAT_SELECT_ASSOCIATIVE.0);
    bytes[50..52].copy_from_slice(&0_u16.to_le_bytes());
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget)?;
    assert_eq!(
        material
            .section_definition(SymbolIndex(0), &mut budget)?
            .ok_or("missing zero association")?
            .association(),
        Some(CoffSectionIndex::new(0))
    );
    Ok(())
}

#[test]
fn absent_nonsection_and_nonpositive_records_are_not_section_declarations()
-> Result<(), Box<dyn std::error::Error>> {
    let mut fixtures = vec![ordinary(0, 0)];
    for section in [0_i16, -1, -2] {
        let mut bytes = ordinary(1, 0);
        bytes[32..34].copy_from_slice(&section.to_le_bytes());
        fixtures.push(bytes);
    }
    for (typ, class) in [
        (0x20_u16, pe::IMAGE_SYM_CLASS_STATIC.0),
        (0, pe::IMAGE_SYM_CLASS_EXTERNAL.0),
    ] {
        let mut bytes = ordinary(1, 0);
        bytes[34..36].copy_from_slice(&typ.to_le_bytes());
        bytes[36] = class;
        fixtures.push(bytes);
    }
    for bytes in fixtures {
        let ctx = context(ResourceBounds::default());
        let mut budget = PassBudget::new(&ctx);
        let material = CoffMaterial::parse(&bytes, &mut budget)?;
        assert!(
            material
                .section_definition(SymbolIndex(0), &mut budget)?
                .is_none()
        );
    }
    Ok(())
}

#[test]
fn auxiliary_count_index_and_truncated_span_have_distinct_causes()
-> Result<(), Box<dyn std::error::Error>> {
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let bytes = ordinary(2, 0);
    let material = CoffMaterial::parse(&bytes, &mut budget)?;
    assert!(matches!(
        material.section_definition(SymbolIndex(0), &mut budget),
        Err(CoffReadError::SectionAuxiliaryCount {
            index: SymbolIndex(0),
            auxiliary: 2
        })
    ));
    assert!(matches!(
        material.section_definition(SymbolIndex(1), &mut budget),
        Err(CoffReadError::SymbolAuxiliary {
            index: SymbolIndex(1)
        })
    ));
    assert!(matches!(
        material.section_definition(SymbolIndex(3), &mut budget),
        Err(CoffReadError::SymbolIndex {
            index: SymbolIndex(3)
        })
    ));
    let mut bytes = ordinary(0, 0);
    let count = size_of::<pe::ImageFileHeader>()
        + std::mem::offset_of!(pe::ImageSymbol, number_of_aux_symbols);
    bytes[count] = 1;
    assert!(matches!(
        CoffMaterial::parse(&bytes, &mut budget),
        Err(CoffReadError::AuxiliarySpan {
            index: SymbolIndex(0),
            auxiliary: 1,
            records: 1,
        })
    ));
    Ok(())
}

#[test]
fn reducing_the_symbol_table_exposes_an_invalid_string_table_before_the_auxiliary_span() {
    let ctx = context(ResourceBounds::default());
    let mut bytes = ordinary(1, 0);
    // The displaced auxiliary starts with u32::MAX, now the string table's declared size.
    bytes[12..16].copy_from_slice(&1_u32.to_le_bytes());
    assert!(matches!(
        CoffMaterial::parse(&bytes, &mut PassBudget::new(&ctx)),
        Err(CoffReadError::Object(_))
    ));
}

#[test]
fn original_spent_entry_memory_and_deadline_are_preserved() -> Result<(), Box<dyn std::error::Error>>
{
    let bytes = ordinary(1, 0);
    let ctx = context(ResourceBounds::default());
    let material = CoffMaterial::parse(&bytes, &mut PassBudget::new(&ctx))?;
    for bounds in [
        ResourceBounds::builder().entry_count(1).build(),
        ResourceBounds::builder().pass_memory_bytes(1).build(),
        ResourceBounds::builder().pass_time_budget_ms(0).build(),
    ] {
        let ctx = context(bounds);
        let mut budget = PassBudget::new(&ctx);
        if bounds == ResourceBounds::builder().entry_count(1).build() {
            budget.charge::<u8>(0)?;
        }
        assert!(matches!(
            material.section_definition(SymbolIndex(0), &mut budget),
            Err(CoffReadError::Stopped(_))
        ));
    }
    Ok(())
}
