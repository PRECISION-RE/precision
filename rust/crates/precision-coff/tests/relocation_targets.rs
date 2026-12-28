//! Evaluated relocation targets: section offsets, section numbers, domains and section addresses.

use object::pe::SymbolSection;
use object::{SectionIndex, SymbolIndex};
use precision_binary_model::ByteCount;
use precision_coff::{
    CoffMaterial, CoffReadError, CoffRelocationTarget, CoffRelocationTargetError,
    CoffSectionOffset, CoffSymbolDomain,
};
use precision_pass_host::PassBudget;

mod support;

use support::{context, object, section};

/// The evaluated target of the first relocation of section one, or the failure to reach that relocation.
fn target_of(
    bytes: &[u8],
) -> Result<Result<CoffRelocationTarget, CoffRelocationTargetError>, Box<dyn std::error::Error>> {
    let ctx = context();
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(bytes, &mut budget)?;
    let mut records = material
        .relocations(SectionIndex(1), &mut budget)?
        .ok_or("section one has no relocation table")?;
    let record = records
        .next_record(&mut budget)?
        .ok_or("section one has no relocation")?;
    Ok(material.relocation_target(&record, &mut budget))
}

#[test]
fn direct_fields_name_the_target_offset_plus_the_stored_field() {
    for typ in [
        object::pe::IMAGE_REL_I386_DIR32.0,
        object::pe::IMAGE_REL_I386_DIR32NB.0,
        object::pe::IMAGE_REL_I386_SECREL.0,
    ] {
        let bytes = object(
            &[
                section(0, &[0x20, 0, 0, 0], &[(0, typ, 0)]),
                section(0, &[0; 0x40], &[]),
            ],
            &[(2, 0x10)],
        );

        assert_eq!(
            target_of(&bytes).unwrap().unwrap(),
            CoffRelocationTarget::SectionOffset {
                section: SectionIndex(2),
                offset: CoffSectionOffset::new(0x30),
            },
            "type {typ:#x}"
        );
    }
}

#[test]
fn rel32_adds_the_stored_field_without_an_instruction_end_correction() {
    for (stored, expected) in [
        ([0x00, 0x00, 0x00, 0x00], 0x100),
        ([0x10, 0x00, 0x00, 0x00], 0x110),
        ([0xfc, 0xff, 0xff, 0xff], 0xfc),
    ] {
        let bytes = object(
            &[
                section(0, &stored, &[(0, object::pe::IMAGE_REL_I386_REL32.0, 0)]),
                section(0, &[0; 0x200], &[]),
            ],
            &[(2, 0x100)],
        );

        assert_eq!(
            target_of(&bytes).unwrap().unwrap(),
            CoffRelocationTarget::SectionOffset {
                section: SectionIndex(2),
                offset: CoffSectionOffset::new(expected),
            }
        );
    }
}

#[test]
fn the_target_keeps_its_own_section_when_it_differs_from_the_field_section() {
    let bytes = object(
        &[
            section(0, &[0; 4], &[(0, object::pe::IMAGE_REL_I386_DIR32.0, 0)]),
            section(0, &[0; 4], &[]),
            section(0, &[0; 4], &[]),
        ],
        &[(3, 0x8)],
    );

    assert_eq!(
        target_of(&bytes).unwrap().unwrap(),
        CoffRelocationTarget::SectionOffset {
            section: SectionIndex(3),
            offset: CoffSectionOffset::new(0x8),
        }
    );
}

#[test]
fn section_fields_name_the_target_section_and_a_nonzero_field_is_its_own_outcome() {
    let zero = object(
        &[
            section(0, &[0, 0], &[(0, object::pe::IMAGE_REL_I386_SECTION.0, 0)]),
            section(0, &[0; 4], &[]),
        ],
        &[(2, 0)],
    );
    let nonzero = object(
        &[
            section(0, &[2, 0], &[(0, object::pe::IMAGE_REL_I386_SECTION.0, 0)]),
            section(0, &[0; 4], &[]),
        ],
        &[(2, 0)],
    );

    assert_eq!(
        target_of(&zero).unwrap().unwrap(),
        CoffRelocationTarget::SectionNumber {
            section: SectionIndex(2),
        }
    );
    assert_eq!(
        target_of(&nonzero).unwrap().unwrap(),
        CoffRelocationTarget::SectionNumberWithField {
            section: SectionIndex(2),
            field: 2,
        }
    );
}

#[test]
fn absolute_padding_names_no_target_and_dereferences_no_symbol() {
    let bytes = object(
        &[section(
            0,
            &[0; 4],
            &[(0, object::pe::IMAGE_REL_I386_ABSOLUTE.0, 99)],
        )],
        &[(1, 0)],
    );

    assert_eq!(
        target_of(&bytes).unwrap().unwrap(),
        CoffRelocationTarget::NoWrite
    );
}

#[test]
fn unsupported_types_keep_the_raw_type_without_an_address() {
    let bytes = object(
        &[
            section(0, &[0; 2], &[(0, object::pe::IMAGE_REL_I386_DIR16.0, 0)]),
            section(0, &[0; 4], &[]),
        ],
        &[(2, 0)],
    );

    assert_eq!(
        target_of(&bytes).unwrap().unwrap(),
        CoffRelocationTarget::Unsupported {
            machine: object::pe::IMAGE_FILE_MACHINE_I386,
            typ: object::pe::RelocationType(object::pe::IMAGE_REL_I386_DIR16.0),
        }
    );
}

/// The symbol and the domain of a refusal that names a primary domain other than a section.
fn refused_domain(error: &CoffRelocationTargetError) -> Option<(SymbolIndex, CoffSymbolDomain)> {
    match *error {
        CoffRelocationTargetError::UndefinedSymbol { symbol } => {
            Some((symbol, CoffSymbolDomain::Undefined))
        }
        CoffRelocationTargetError::CommonSymbol { symbol, size } => {
            Some((symbol, CoffSymbolDomain::Common(size)))
        }
        CoffRelocationTargetError::AbsoluteSymbol { symbol } => {
            Some((symbol, CoffSymbolDomain::Absolute))
        }
        CoffRelocationTargetError::DebugSymbol { symbol } => {
            Some((symbol, CoffSymbolDomain::Debug))
        }
        CoffRelocationTargetError::InvalidSymbolSection { symbol, section } => {
            Some((symbol, CoffSymbolDomain::Invalid(section)))
        }
        _ => None,
    }
}

#[test]
fn every_primary_domain_other_than_a_section_is_refused_with_its_domain() {
    let cases = [
        ((0, 0), CoffSymbolDomain::Undefined),
        ((0, 8), CoffSymbolDomain::Common(ByteCount::new(8))),
        ((-1, 0), CoffSymbolDomain::Absolute),
        ((-2, 0), CoffSymbolDomain::Debug),
        ((-3, 0), CoffSymbolDomain::Invalid(SymbolSection(-3))),
    ];
    let symbols: Vec<(i16, u32)> = cases
        .iter()
        .map(|(symbol, _)| *symbol)
        .chain([(2, 0)])
        .collect();
    for (index, (_, domain)) in cases.into_iter().enumerate() {
        let bytes = object(
            &[
                section(
                    0,
                    &[0; 4],
                    &[(
                        0,
                        object::pe::IMAGE_REL_I386_DIR32.0,
                        u32::try_from(index).unwrap_or(u32::MAX),
                    )],
                ),
                section(0, &[0; 4], &[]),
            ],
            &symbols,
        );

        let error = target_of(&bytes).unwrap().unwrap_err();

        assert_eq!(
            refused_domain(&error),
            Some((SymbolIndex(index), domain)),
            "symbol {index}: {error:?}"
        );
    }
}

#[test]
fn a_nonzero_address_of_the_field_section_is_refused_in_that_section() {
    let bytes = object(
        &[
            section(
                0x1000,
                &[0; 4],
                &[(0, object::pe::IMAGE_REL_I386_DIR32.0, 0)],
            ),
            section(0, &[0; 4], &[]),
        ],
        &[(2, 0)],
    );

    assert!(matches!(
        target_of(&bytes).unwrap().unwrap_err(),
        CoffRelocationTargetError::NonzeroSectionAddress {
            section: SectionIndex(1),
            address: 0x1000,
        }
    ));
}

#[test]
fn a_nonzero_address_of_the_destination_section_is_refused_in_that_section() {
    let bytes = object(
        &[
            section(0, &[0; 4], &[(0, object::pe::IMAGE_REL_I386_DIR32.0, 0)]),
            section(0x2000, &[0; 4], &[]),
        ],
        &[(2, 0)],
    );

    assert!(matches!(
        target_of(&bytes).unwrap().unwrap_err(),
        CoffRelocationTargetError::NonzeroSectionAddress {
            section: SectionIndex(2),
            address: 0x2000,
        }
    ));
}

#[test]
fn a_nonzero_address_of_an_unrelated_section_is_not_refused() {
    let bytes = object(
        &[
            section(0, &[0; 4], &[(0, object::pe::IMAGE_REL_I386_DIR32.0, 0)]),
            section(0, &[0; 4], &[]),
            section(0x3000, &[0; 4], &[]),
        ],
        &[(2, 0)],
    );

    assert_eq!(
        target_of(&bytes).unwrap().unwrap(),
        CoffRelocationTarget::SectionOffset {
            section: SectionIndex(2),
            offset: CoffSectionOffset::new(0),
        }
    );
}

#[test]
fn an_absent_destination_section_is_a_read_refusal_naming_the_section() {
    let bytes = object(
        &[
            section(0, &[0; 4], &[(0, object::pe::IMAGE_REL_I386_DIR32.0, 0)]),
            section(0, &[0; 4], &[]),
        ],
        &[(5, 0)],
    );

    assert!(matches!(
        target_of(&bytes).unwrap().unwrap_err(),
        CoffRelocationTargetError::Read(CoffReadError::SectionIndex {
            section: SectionIndex(5)
        })
    ));
}
