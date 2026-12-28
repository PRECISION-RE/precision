//! Original function auxiliaries, raw symbol links and complete physical record spans.

use object::{SymbolIndex, pe};
use precision_coff::{CoffMaterial, CoffReadError};
use precision_pass_host::{PassBudget, PassContext};
use precision_resource_bounds::ResourceBounds;

fn context(bounds: ResourceBounds) -> PassContext {
    precision_fixtures::checked_pass_context(&bounds, CoffMaterial::resource_declarations())
}

fn auxiliary() -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&0x8000_0002_u32.to_le_bytes());
    bytes.extend_from_slice(&0x8000_0001_u32.to_le_bytes());
    bytes.extend_from_slice(&u32::MAX.to_le_bytes());
    bytes.extend_from_slice(&0x8000_0003_u32.to_le_bytes());
    bytes.extend_from_slice(&[0xa5, 0xa6]);
    bytes
}

fn ordinary(auxiliaries: u8) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&pe::IMAGE_FILE_MACHINE_I386.0.to_le_bytes());
    bytes.extend_from_slice(&[0; 6]);
    bytes.extend_from_slice(&20_u32.to_le_bytes());
    bytes.extend_from_slice(&(1 + u32::from(auxiliaries)).to_le_bytes());
    bytes.extend_from_slice(&[0; 4]);
    bytes.extend_from_slice(b"_sample\0");
    bytes.extend_from_slice(&7_u32.to_le_bytes());
    bytes.extend_from_slice(&1_i16.to_le_bytes());
    bytes.extend_from_slice(&0x20_u16.to_le_bytes());
    bytes.extend_from_slice(&[2, auxiliaries]);
    for _ in 0..auxiliaries {
        bytes.extend_from_slice(&auxiliary());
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
    bytes.extend_from_slice(b"_large\0\0");
    bytes.extend_from_slice(&7_u32.to_le_bytes());
    bytes.extend_from_slice(&0x1_0001_i32.to_le_bytes());
    bytes.extend_from_slice(&0x20_u16.to_le_bytes());
    bytes.extend_from_slice(&[2, 1]);
    bytes.extend_from_slice(&auxiliary());
    bytes.extend_from_slice(&[0xa7, 0xa8]);
    bytes.extend_from_slice(&4_u32.to_le_bytes());
    bytes
}

#[test]
fn original_fields_keep_full_width_symbol_links_and_zero_declared_size()
-> Result<(), Box<dyn std::error::Error>> {
    let context = context(ResourceBounds::default());
    for total in [0x8000_0001_u32, 0] {
        let mut bytes = ordinary(1);
        bytes[42..46].copy_from_slice(&total.to_le_bytes());
        let mut budget = PassBudget::new(&context);
        let material = CoffMaterial::parse(&bytes, &mut budget)?;
        let definition = material
            .function_definition(SymbolIndex(0), &mut budget)?
            .ok_or("missing definition")?;
        assert_eq!(definition.total_size().get(), u64::from(total));
        assert_eq!(definition.tag_index(), SymbolIndex(0x8000_0002));
        assert_eq!(definition.next_function(), SymbolIndex(0x8000_0003));
        assert_eq!(definition.line_number_offset().get(), u64::from(u32::MAX));
        assert_eq!(definition.original().auxiliary_records, &bytes[38..56]);
        assert_eq!(definition.original().file_offset.get(), 20);
        assert_eq!(definition.original().value, 7);
        assert_eq!(definition.auxiliary().unused, [0xa5, 0xa6]);
    }
    Ok(())
}

#[test]
fn big_object_auxiliary_padding_and_extended_section_domain_are_retained()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = big();
    let context = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&context);
    let material = CoffMaterial::parse(&bytes, &mut budget)?;
    let definition = material
        .function_definition(SymbolIndex(0), &mut budget)?
        .ok_or("missing big definition")?;
    assert_eq!(definition.original().raw_record.len(), 20);
    assert_eq!(definition.original().section_number.0, 0x1_0001);
    assert_eq!(definition.original().auxiliary_records, &bytes[76..96]);
    assert_eq!(definition.original().auxiliary_records[18..], [0xa7, 0xa8]);
    assert_eq!(definition.total_size().get(), 0x8000_0001);
    assert_eq!(definition.next_function(), SymbolIndex(0x8000_0003));
    Ok(())
}

#[test]
fn absent_auxiliaries_nonfunctions_and_nonpositive_domains_supply_no_definition()
-> Result<(), Box<dyn std::error::Error>> {
    let context = context(ResourceBounds::default());
    let mut fixtures = vec![ordinary(0)];
    for section in [0_i16, -1, -2] {
        let mut bytes = ordinary(1);
        bytes[32..34].copy_from_slice(&section.to_le_bytes());
        fixtures.push(bytes);
    }
    let mut file_record = ordinary(1);
    file_record[36] = pe::IMAGE_SYM_CLASS_FILE.0;
    fixtures.push(file_record);
    let mut nonfunction = ordinary(1);
    nonfunction[34..36].fill(0);
    fixtures.push(nonfunction);
    for bytes in fixtures {
        let mut budget = PassBudget::new(&context);
        let material = CoffMaterial::parse(&bytes, &mut budget)?;
        assert!(
            material
                .function_definition(SymbolIndex(0), &mut budget)?
                .is_none()
        );
    }
    Ok(())
}

#[test]
fn native_static_function_classification_preserves_its_original_symbol()
-> Result<(), Box<dyn std::error::Error>> {
    let mut bytes = ordinary(1);
    bytes[36] = pe::IMAGE_SYM_CLASS_STATIC.0;
    let context = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&context);
    let material = CoffMaterial::parse(&bytes, &mut budget)?;
    let definition = material
        .function_definition(SymbolIndex(0), &mut budget)?
        .ok_or("missing static definition")?;
    assert_eq!(
        definition.original().storage_class,
        pe::IMAGE_SYM_CLASS_STATIC
    );
    Ok(())
}

#[test]
fn multiple_auxiliaries_and_nonprimary_indices_keep_distinct_causes()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = ordinary(2);
    let context = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&context);
    let material = CoffMaterial::parse(&bytes, &mut budget)?;
    assert!(matches!(
        material.function_definition(SymbolIndex(0), &mut budget),
        Err(CoffReadError::FunctionAuxiliaryCount {
            index: SymbolIndex(0),
            auxiliary: 2
        })
    ));
    assert!(matches!(
        material.function_definition(SymbolIndex(1), &mut budget),
        Err(CoffReadError::SymbolAuxiliary {
            index: SymbolIndex(1)
        })
    ));
    assert!(matches!(
        material.function_definition(SymbolIndex(3), &mut budget),
        Err(CoffReadError::SymbolIndex {
            index: SymbolIndex(3)
        })
    ));
    Ok(())
}

#[test]
fn original_spent_memory_and_deadline_cannot_be_reset_by_auxiliary_lookup()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = ordinary(1);
    let parsed = context(ResourceBounds::default());
    let material = CoffMaterial::parse(&bytes, &mut PassBudget::new(&parsed))?;
    let memory = context(
        ResourceBounds::builder()
            .pass_memory_bytes(1_048_576)
            .build(),
    );
    let mut budget = PassBudget::new(&memory);
    budget.charge_payload(1_048_576)?;
    assert!(matches!(
        material.function_definition(SymbolIndex(0), &mut budget),
        Err(CoffReadError::Stopped(_))
    ));
    let expired = context(ResourceBounds::builder().pass_time_budget_ms(0).build());
    assert!(matches!(
        material.function_definition(SymbolIndex(0), &mut PassBudget::new(&expired)),
        Err(CoffReadError::Stopped(_))
    ));
    Ok(())
}
