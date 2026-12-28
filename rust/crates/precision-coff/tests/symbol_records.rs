//! Positional COFF symbols, raw name origins, complete auxiliary spans and pass bounds.

use object::{FileKind, SymbolIndex};
use precision_coff::{CoffMaterial, CoffNameOrigin, CoffReadError};
use precision_pass_host::{PassBudget, PassContext};
use precision_resource_bounds::ResourceBounds;

fn context(bounds: ResourceBounds) -> PassContext {
    precision_fixtures::checked_pass_context(&bounds, CoffMaterial::resource_declarations())
}

fn ordinary() -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&object::pe::IMAGE_FILE_MACHINE_I386.0.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.extend_from_slice(&20_u32.to_le_bytes());
    bytes.extend_from_slice(&3_u32.to_le_bytes());
    bytes.extend_from_slice(&[0; 4]);
    bytes.extend_from_slice(b"_first\0\0");
    bytes.extend_from_slice(&0x8000_0001_u32.to_le_bytes());
    bytes.extend_from_slice(&(-1_i16).to_le_bytes());
    bytes.extend_from_slice(&0x20_u16.to_le_bytes());
    bytes.extend_from_slice(&[2, 1]);
    bytes.extend_from_slice(&[0xa5; 18]);
    bytes.extend_from_slice(&[0; 4]);
    bytes.extend_from_slice(&4_u32.to_le_bytes());
    bytes.extend_from_slice(&99_u32.to_le_bytes());
    bytes.extend_from_slice(&0_i16.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&[2, 0]);
    bytes.extend_from_slice(&14_u32.to_le_bytes());
    bytes.extend_from_slice(b"long_name\0");
    bytes
}

#[test]
fn raw_positions_auxiliaries_and_symbol_domains_are_not_image_addresses() {
    let bytes = ordinary();
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();
    assert_eq!(material.format(), FileKind::Coff);
    assert_eq!(material.machine(), object::pe::IMAGE_FILE_MACHINE_I386);
    assert_eq!(material.bytes(), bytes);
    assert!(material.import().is_none());
    let mut symbols = material.symbols().unwrap();
    let first = symbols.next_record(&mut budget).unwrap().unwrap();
    assert_eq!(first.index, SymbolIndex(0));
    assert_eq!(first.file_offset.get(), 20);
    assert_eq!(first.name, b"_first");
    assert_eq!(first.name_origin, CoffNameOrigin::Inline);
    assert_eq!(first.value, 0x8000_0001);
    assert_eq!(first.section_number.0, -1);
    assert_eq!(first.auxiliary_records, [0xa5; 18]);
    let next = symbols.next_record(&mut budget).unwrap().unwrap();
    assert_eq!(next.index, SymbolIndex(2));
    assert_eq!(next.file_offset.get(), 56);
    assert_eq!(next.name, b"long_name");
    assert_eq!(next.name_origin, CoffNameOrigin::StringTable { offset: 4 });
    assert_eq!(next.section_number.0, 0);
    assert_eq!(next.value, 99);
    assert_eq!(next.auxiliary_records, [] as [u8; 0]);
    assert!(symbols.next_record(&mut budget).unwrap().is_none());
}

#[test]
fn truncated_declared_auxiliaries_are_not_silently_skipped() {
    let mut bytes = ordinary();
    bytes[73] = 1;
    let ctx = context(ResourceBounds::default());
    assert!(matches!(
        CoffMaterial::parse(&bytes, &mut PassBudget::new(&ctx)),
        Err(CoffReadError::AuxiliarySpan {
            index: SymbolIndex(2),
            auxiliary: 1,
            records: 3
        })
    ));
}

#[test]
fn invalid_name_offsets_and_unterminated_strings_keep_the_original_index() {
    let ctx = context(ResourceBounds::default());
    let mut invalid = ordinary();
    invalid[60..64].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(
        CoffMaterial::parse(&invalid, &mut PassBudget::new(&ctx)),
        Err(CoffReadError::Name {
            index: SymbolIndex(2),
            offset: u32::MAX
        })
    ));
    let mut unterminated = ordinary();
    *unterminated.last_mut().unwrap() = b'x';
    assert!(matches!(
        CoffMaterial::parse(&unterminated, &mut PassBudget::new(&ctx)),
        Err(CoffReadError::Name {
            index: SymbolIndex(2),
            offset: 4
        })
    ));
}

#[test]
fn string_table_length_prefix_is_never_a_symbol_name() {
    let ctx = context(ResourceBounds::default());
    for offset in 0..4_u32 {
        let mut bytes = ordinary();
        bytes[60..64].copy_from_slice(&offset.to_le_bytes());
        assert!(matches!(
            CoffMaterial::parse(&bytes, &mut PassBudget::new(&ctx)),
            Err(CoffReadError::Name { index: SymbolIndex(2), offset: actual }) if actual == offset
        ));
    }
}

#[test]
fn short_imports_retain_declarations_without_object_symbols() {
    let bytes = precision_fixtures::short_import_object();
    let ctx = context(ResourceBounds::default());
    let material = CoffMaterial::parse(&bytes, &mut PassBudget::new(&ctx)).unwrap();
    assert_eq!(material.format(), FileKind::CoffImport);
    assert_eq!(material.machine(), object::pe::IMAGE_FILE_MACHINE_I386);
    assert_eq!(
        material.import_header().unwrap().name_type(),
        object::pe::IMPORT_OBJECT_NAME_NO_PREFIX
    );
    assert_eq!(material.bytes(), bytes);
    assert!(material.symbols().is_none());
    assert!(
        material
            .symbol(SymbolIndex(0), &mut PassBudget::new(&ctx))
            .unwrap()
            .is_none()
    );
    let declaration = material.import().unwrap();
    assert_eq!(declaration.symbol(), b"_sample");
    assert_eq!(declaration.dll(), b"x.dll");
    assert!(matches!(
        declaration.import(),
        object::read::coff::ImportName::Name(b"sample")
    ));
}

#[test]
fn every_truncated_object_prefix_is_refused_without_partial_success() {
    let bytes = ordinary();
    let ctx = context(ResourceBounds::default());
    for end in 0..bytes.len() {
        assert!(
            CoffMaterial::parse(&bytes[..end], &mut PassBudget::new(&ctx)).is_err(),
            "prefix {end}"
        );
    }
}

#[test]
fn machine_zero_weak_alias_material_retains_raw_symbol_domains() {
    let mut bytes = ordinary();
    bytes[..2].fill(0);
    let ctx = context(ResourceBounds::default());
    let material = CoffMaterial::parse(&bytes, &mut PassBudget::new(&ctx)).unwrap();
    assert_eq!(material.format(), FileKind::Coff);
    assert_eq!(material.machine(), object::pe::IMAGE_FILE_MACHINE_UNKNOWN);
    assert_eq!(material.bytes(), bytes);
}

#[test]
fn missing_symbol_pointer_cannot_erase_the_declared_table() {
    let mut bytes = ordinary();
    bytes[8..12].fill(0);
    let ctx = context(ResourceBounds::default());
    assert!(matches!(
        CoffMaterial::parse(&bytes, &mut PassBudget::new(&ctx)),
        Err(CoffReadError::SymbolTableCount {
            declared: 3,
            backed: 0
        })
    ));
}

#[test]
fn big_object_records_preserve_twenty_byte_auxiliaries_and_extended_section_domain() {
    for version in [2_u16, 3, u16::MAX] {
        let mut bytes = vec![0; 56];
        bytes[2..4].copy_from_slice(&0xffff_u16.to_le_bytes());
        bytes[4..6].copy_from_slice(&version.to_le_bytes());
        bytes[6..8].copy_from_slice(&object::pe::IMAGE_FILE_MACHINE_I386.0.to_le_bytes());
        bytes[12..28].copy_from_slice(&object::pe::ANON_OBJECT_HEADER_BIGOBJ_CLASS_ID.0);
        bytes[48..52].copy_from_slice(&56_u32.to_le_bytes());
        bytes[52..56].copy_from_slice(&2_u32.to_le_bytes());
        bytes.extend_from_slice(b"_large\0\0");
        bytes.extend_from_slice(&0x8000_0001_u32.to_le_bytes());
        bytes.extend_from_slice(&0x1_0001_i32.to_le_bytes());
        bytes.extend_from_slice(&0x20_u16.to_le_bytes());
        bytes.extend_from_slice(&[2, 1]);
        bytes.extend_from_slice(&[0xa5; 20]);
        bytes.extend_from_slice(&4_u32.to_le_bytes());
        let ctx = context(ResourceBounds::default());
        let mut budget = PassBudget::new(&ctx);
        let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();
        assert_eq!(material.format(), FileKind::CoffBig);
        let mut symbols = material.symbols().unwrap();
        let record = symbols.next_record(&mut budget).unwrap().unwrap();
        assert_eq!(record.raw_record.len(), 20);
        assert_eq!(record.file_offset.get(), 56);
        assert_eq!(record.name, b"_large");
        assert_eq!(record.section_number.0, 0x1_0001);
        assert_eq!(record.auxiliary_records, [0xa5; 20]);
        let positional = material
            .symbol(SymbolIndex(0), &mut budget)
            .unwrap()
            .unwrap();
        assert_eq!(positional.raw_record, record.raw_record);
        assert_eq!(positional.auxiliary_records, record.auxiliary_records);
        assert_eq!(positional.section_number, record.section_number);
        assert!(symbols.next_record(&mut budget).unwrap().is_none());
    }
}

#[test]
fn original_entry_memory_input_and_deadline_bounds_remain_cumulative() {
    let bytes = ordinary();
    for bounds in [
        ResourceBounds::builder().entry_count(1).build(),
        ResourceBounds::builder().pass_memory_bytes(1).build(),
        ResourceBounds::builder().input_size_bytes(1).build(),
        ResourceBounds::builder().pass_time_budget_ms(0).build(),
    ] {
        let ctx = context(bounds);
        assert!(matches!(
            CoffMaterial::parse(&bytes, &mut PassBudget::new(&ctx)),
            Err(CoffReadError::Stopped(_))
        ));
    }
}

#[test]
fn prior_cardinality_and_memory_are_not_restarted_by_material_parsing() {
    let bytes = ordinary();
    let ctx = context(ResourceBounds::builder().entry_count(4).build());
    let mut budget = PassBudget::new(&ctx);
    budget.charge::<u8>(0).unwrap();
    budget.charge::<u8>(0).unwrap();
    assert!(matches!(
        CoffMaterial::parse(&bytes, &mut budget),
        Err(CoffReadError::Stopped(_))
    ));
    let ctx = context(
        ResourceBounds::builder()
            .pass_memory_bytes(1_048_576)
            .build(),
    );
    let mut budget = PassBudget::new(&ctx);
    budget.charge_payload(1_048_576).unwrap();
    assert!(matches!(
        CoffMaterial::parse(&bytes, &mut budget),
        Err(CoffReadError::Stopped(_))
    ));
}

#[test]
fn direct_primary_lookup_preserves_original_positions_without_advancing_a_cursor()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = ordinary();
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget)?;
    let later = material
        .symbol(SymbolIndex(2), &mut budget)?
        .ok_or("missing primary")?;
    assert_eq!(later.index, SymbolIndex(2));
    assert_eq!(later.file_offset.get(), 56);
    assert_eq!(later.name, b"long_name");
    assert_eq!(
        later.raw_record,
        bytes.get(56..74).ok_or("missing fixture record")?
    );
    let earlier = material
        .symbol(SymbolIndex(0), &mut budget)?
        .ok_or("missing primary")?;
    assert_eq!(earlier.index, SymbolIndex(0));
    assert_eq!(earlier.file_offset.get(), 20);
    assert_eq!(earlier.auxiliary_records, [0xa5; 18]);
    let repeated = material
        .symbol(SymbolIndex(2), &mut budget)?
        .ok_or("missing primary")?;
    assert_eq!(repeated.raw_record, later.raw_record);
    assert_eq!(repeated.name_origin, later.name_origin);
    Ok(())
}

#[test]
fn direct_lookup_distinguishes_auxiliary_indices_from_absent_indices()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = ordinary();
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget)?;
    assert!(matches!(
        material.symbol(SymbolIndex(1), &mut budget),
        Err(CoffReadError::SymbolAuxiliary {
            index: SymbolIndex(1)
        })
    ));
    for absent in [3, usize::MAX] {
        assert!(matches!(
            material.symbol(SymbolIndex(absent), &mut budget),
            Err(CoffReadError::SymbolIndex { index }) if index == SymbolIndex(absent)
        ));
    }
    assert!(material.symbol(SymbolIndex(2), &mut budget)?.is_some());
    Ok(())
}

#[test]
fn direct_lookup_keeps_the_original_consumed_entry_budget() -> Result<(), Box<dyn std::error::Error>>
{
    let bytes = ordinary();
    let ctx = context(ResourceBounds::builder().entry_count(4).build());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget)?;
    assert!(material.symbol(SymbolIndex(2), &mut budget)?.is_some());
    assert!(matches!(
        material.symbol(SymbolIndex(0), &mut budget),
        Err(CoffReadError::Stopped(_))
    ));
    Ok(())
}
