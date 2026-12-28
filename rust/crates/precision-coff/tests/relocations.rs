//! Complete raw relocation fields, primary-symbol references and overflow metadata.

use object::SectionIndex;
use precision_coff::{CoffMaterial, CoffReadError, CoffRelocationField, CoffSectionBacking};
use precision_pass_host::{PassBudget, PassContext};
use precision_resource_bounds::ResourceBounds;

fn context() -> PassContext {
    let bounds = ResourceBounds::default();
    precision_fixtures::checked_pass_context(&bounds, CoffMaterial::resource_declarations())
}

fn image(typ: u16, symbol: u32, section_bytes: &[u8], offset: u32) -> Vec<u8> {
    let pointer = 60_u32 + u32::try_from(section_bytes.len()).unwrap_or(u32::MAX);
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&object::pe::IMAGE_FILE_MACHINE_I386.0.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.extend_from_slice(&(pointer + 10).to_le_bytes());
    bytes.extend_from_slice(&2_u32.to_le_bytes());
    bytes.extend_from_slice(&[0; 4]);
    bytes.extend_from_slice(b".text\0\0\0");
    bytes.extend_from_slice(&[0; 8]);
    bytes.extend_from_slice(
        &u32::try_from(section_bytes.len())
            .unwrap_or(u32::MAX)
            .to_le_bytes(),
    );
    bytes.extend_from_slice(&60_u32.to_le_bytes());
    bytes.extend_from_slice(&pointer.to_le_bytes());
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&precision_fixtures::TEXT_CHARACTERISTICS.to_le_bytes());
    bytes.extend_from_slice(section_bytes);
    bytes.extend_from_slice(&offset.to_le_bytes());
    bytes.extend_from_slice(&symbol.to_le_bytes());
    bytes.extend_from_slice(&typ.to_le_bytes());
    bytes.extend_from_slice(b"_target\0");
    bytes.extend_from_slice(&[0; 8]);
    bytes.extend_from_slice(&[2, 1]);
    bytes.extend_from_slice(&[0; 18]);
    bytes.extend_from_slice(&4_u32.to_le_bytes());
    bytes
}

#[test]
fn supported_fields_keep_unsigned_original_addends_without_rel32_adjustment() {
    for (typ, section_bytes, expected) in [
        (0x6_u16, vec![0x80, 0xff, 0xff, 0xff], 0xffff_ff80),
        (0x7, vec![0x81, 0xff, 0xff, 0xff], 0xffff_ff81),
        (0x14, vec![0xfc, 0xff, 0xff, 0xff], 0xffff_fffc),
        (0xa, vec![0xff, 0xff], 0xffff),
        (0xb, vec![0x82, 0xff, 0xff, 0xff], 0xffff_ff82),
    ] {
        let bytes = image(typ, 0, &section_bytes, 0);
        let ctx = context();
        let mut budget = PassBudget::new(&ctx);
        let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();
        let mut records = material
            .relocations(SectionIndex(1), &mut budget)
            .unwrap()
            .unwrap();
        let record = records.next_record(&mut budget).unwrap().unwrap();
        assert_eq!(record.ordinal, 0);
        assert_eq!(record.file_offset.get(), 60 + section_bytes.len() as u64);
        let CoffRelocationField::Encoded {
            bytes: encoded,
            bits,
        } = record.field
        else {
            panic!("known field must be backed")
        };
        assert_eq!(encoded, section_bytes);
        assert_eq!(bits, expected);
        assert!(records.next_record(&mut budget).unwrap().is_none());
    }
}

#[test]
fn every_full_field_byte_must_fit_the_original_section() {
    for (typ, width) in [(0x6_u16, 4), (0x7, 4), (0x14, 4), (0xa, 2), (0xb, 4)] {
        for length in 0..width {
            let bytes = image(typ, 0, &vec![0; length], 0);
            let ctx = context();
            let mut budget = PassBudget::new(&ctx);
            let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();
            let mut records = material
                .relocations(SectionIndex(1), &mut budget)
                .unwrap()
                .unwrap();
            assert!(
                matches!(records.next_record(&mut budget), Err(CoffReadError::RelocationFieldBacking { width: actual, .. }) if actual == width)
            );
        }
        let bytes = image(typ, 0, &[0; 4], u32::MAX);
        let ctx = context();
        let mut budget = PassBudget::new(&ctx);
        let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();
        let mut records = material
            .relocations(SectionIndex(1), &mut budget)
            .unwrap()
            .unwrap();
        assert!(matches!(
            records.next_record(&mut budget),
            Err(CoffReadError::RelocationFieldBacking {
                offset: u32::MAX,
                ..
            })
        ));
    }
}

#[test]
fn auxiliary_and_absent_symbol_targets_have_distinct_refusals() {
    for (symbol, auxiliary) in [(1, true), (2, false)] {
        let bytes = image(0x6, symbol, &[0; 4], 0);
        let ctx = context();
        let mut budget = PassBudget::new(&ctx);
        let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();
        let mut records = material
            .relocations(SectionIndex(1), &mut budget)
            .unwrap()
            .unwrap();
        match records.next_record(&mut budget) {
            Err(CoffReadError::RelocationAuxiliaryTarget { symbol: actual, .. }) if auxiliary => {
                assert_eq!(actual.0, 1);
            }
            Err(CoffReadError::RelocationSymbolAbsent { symbol: actual, .. }) if !auxiliary => {
                assert_eq!(actual.0, 2);
            }
            other => panic!("wrong original target refusal: {other:?}"),
        }
    }
}

#[test]
fn absolute_padding_and_unknown_types_do_not_invent_field_bytes() {
    let ctx = context();
    for (typ, symbol, no_write) in [(0, u32::MAX, true), (0x7777, 0, false)] {
        let bytes = image(typ, symbol, &[], u32::MAX);
        let mut budget = PassBudget::new(&ctx);
        let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();
        let mut records = material
            .relocations(SectionIndex(1), &mut budget)
            .unwrap()
            .unwrap();
        let field = records.next_record(&mut budget).unwrap().unwrap().field;
        assert_eq!(matches!(field, CoffRelocationField::NoWrite), no_write);
        assert_eq!(
            matches!(field, CoffRelocationField::Unsupported { .. }),
            !no_write
        );
    }
}

#[test]
fn bss_is_unbacked_while_its_original_header_size_is_retained() {
    let mut bytes = image(0, 0, &[0; 4], 0);
    bytes[56..60].copy_from_slice(&0x80_u32.to_le_bytes());
    bytes[40..44].fill(0);
    let ctx = context();
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();
    let section = material
        .section(SectionIndex(1), &mut budget)
        .unwrap()
        .unwrap();
    assert!(matches!(section.backing, CoffSectionBacking::Unbacked { size } if size.get() == 4));
}

#[test]
fn overflow_metadata_keeps_physical_ordinals_and_is_not_a_relocation() {
    let real_count = 65_536_u32;
    let mut bytes = image(0, 0, &[], 0);
    bytes.truncate(60);
    bytes[8..16].fill(0);
    bytes[52..54].copy_from_slice(&u16::MAX.to_le_bytes());
    bytes[56..60].copy_from_slice(&0x6100_0020_u32.to_le_bytes());
    bytes.extend_from_slice(&(real_count + 1).to_le_bytes());
    bytes.extend_from_slice(&[0; 6]);
    bytes.resize(60 + (real_count as usize + 1) * 10, 0);
    let ctx = context();
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();
    let mut records = material
        .relocations(SectionIndex(1), &mut budget)
        .unwrap()
        .unwrap();
    assert_eq!(
        records
            .overflow_record()
            .unwrap()
            .virtual_address
            .get(object::LittleEndian),
        real_count + 1
    );
    let first = records.next_record(&mut budget).unwrap().unwrap();
    assert_eq!(first.ordinal, 1);
    assert_eq!(first.file_offset.get(), 70);
    assert!(matches!(first.field, CoffRelocationField::NoWrite));
    let mut count = 1;
    while records.next_record(&mut budget).unwrap().is_some() {
        count += 1;
    }
    assert_eq!(count, real_count);
}

#[test]
fn relocation_table_pointer_and_overflow_flag_refusals_remain_distinct() {
    let ctx = context();
    let mut bytes = image(6, 0, &[0; 4], 0);
    bytes[44..48].fill(0);
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();
    assert!(matches!(
        material.relocations(SectionIndex(1), &mut budget),
        Err(CoffReadError::RelocationPointer { .. })
    ));
    let mut bytes = image(6, 0, &[0; 4], 0);
    bytes[56..60].copy_from_slice(&0x6100_0020_u32.to_le_bytes());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();
    assert!(matches!(
        material.relocations(SectionIndex(1), &mut budget),
        Err(CoffReadError::RelocationOverflowHeader { count: 1, .. })
    ));
}

#[test]
fn overflow_backing_symbol_and_type_have_distinct_original_causes() {
    let ctx = context();
    for cause in 0..3 {
        let mut bytes = image(0, 0, &[], 1);
        bytes[52..54].copy_from_slice(&u16::MAX.to_le_bytes());
        bytes[56..60].copy_from_slice(&0x6100_0020_u32.to_le_bytes());
        match cause {
            0 => bytes[44..48].copy_from_slice(&u32::MAX.to_le_bytes()),
            1 => bytes[64..68].copy_from_slice(&1_u32.to_le_bytes()),
            _ => bytes[68..70].copy_from_slice(&6_u16.to_le_bytes()),
        }
        let mut budget = PassBudget::new(&ctx);
        let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();
        let error = material
            .relocations(SectionIndex(1), &mut budget)
            .unwrap_err();
        match (cause, error) {
            (0, CoffReadError::RelocationOverflowBacking { offset, .. }) => {
                assert_eq!(offset, u32::MAX);
            }
            (1, CoffReadError::RelocationOverflowSymbol { symbol, .. }) => assert_eq!(symbol, 1),
            (2, CoffReadError::RelocationOverflowType { typ, .. }) => assert_eq!(typ.0, 6),
            (_, other) => panic!("wrong original overflow refusal: {other:?}"),
        }
    }
}

#[test]
fn unsupported_machine_retains_raw_type_without_inventing_i386_field_semantics() {
    let mut bytes = image(6, 0, &[], u32::MAX);
    bytes[..2].copy_from_slice(&0x8664_u16.to_le_bytes());
    let ctx = context();
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();
    let mut records = material
        .relocations(SectionIndex(1), &mut budget)
        .unwrap()
        .unwrap();
    let record = records.next_record(&mut budget).unwrap().unwrap();
    assert!(
        matches!(record.field, CoffRelocationField::Unsupported { machine, typ }
        if machine.0 == 0x8664 && typ.0 == 6)
    );
    assert_eq!(
        record.raw.virtual_address.get(object::LittleEndian),
        u32::MAX
    );
}
