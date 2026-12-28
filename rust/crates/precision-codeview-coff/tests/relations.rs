//! Original source location relations with independent fixture requirements.

mod support;

use object::SectionIndex;
use precision_codeview_coff::{CodeViewCoffReadError, CodeViewCoffSection};
use precision_coff::{CoffMaterial, CoffSectionBacking};
use precision_pass_host::{PassBudget, PassContext};
use precision_resource_bounds::ResourceBounds;
use support::fixture::{LOCATION_RELOCATIONS, object};

fn context(bounds: ResourceBounds) -> PassContext {
    precision_fixtures::checked_pass_context(&bounds, CodeViewCoffSection::resource_declarations())
}

#[test]
fn separate_primary_targets_share_the_section_without_equating_symbol_values()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = object(&LOCATION_RELOCATIONS, &[(16, 1), (0, 1)], (0, 0), 8);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget)?;
    let section = CodeViewCoffSection::parse(&material, SectionIndex(2), &mut budget)?
        .ok_or("missing section")?;
    let stream = section.streams().first().ok_or("missing stream")?;
    let outcome = stream.procedures().first().ok_or("missing procedure")?;
    let procedure = outcome
        .procedure()
        .as_ref()
        .map_err(|error| format!("{error:?}"))?;
    let location = procedure
        .location()
        .as_ref()
        .map_err(|error| format!("{error:?}"))?;
    assert_ne!(
        location.offset_symbol().index,
        location.segment_symbol().index
    );
    assert_ne!(
        location.offset_symbol().value,
        location.segment_symbol().value
    );
    let code = location
        .code()
        .as_ref()
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(code.start().get(), 116);
    assert_eq!(code.bytes(), &[0x90; 8]);
    let CoffSectionBacking::Backed { offset: origin, .. } = code.section().backing else {
        return Err("the code section is unbacked".into());
    };
    assert_eq!(u64::from(code.section_offset().get()) + origin.get(), 116);
    assert_eq!(code.range().length(), 8);
    assert_eq!(code.section().index, SectionIndex(1));
    assert!(
        stream
            .scopes()
            .scope(outcome.symbol().offset)
            .ok_or("missing scope")?
            .sequential_scope
            .is_ok()
    );
    assert_eq!(stream.records().len(), 2);
    assert_eq!(section.relocations().len(), 2);
    assert_eq!(section.subsections().len(), 1);
    Ok(())
}

#[test]
fn negative_secrel_addends_keep_original_bits_and_modular_source_coordinates()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = object(
        &LOCATION_RELOCATIONS,
        &[(32, 1), (0, 1)],
        (0xffff_fff0, 0),
        8,
    );
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget)?;
    let section = CodeViewCoffSection::parse(&material, SectionIndex(2), &mut budget)?
        .ok_or("missing section")?;
    let location = section
        .streams()
        .first()
        .ok_or("missing stream")?
        .procedures()
        .first()
        .ok_or("missing procedure")?
        .procedure()
        .as_ref()
        .map_err(|error| format!("{error:?}"))?
        .location()
        .as_ref()
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(
        location
            .code()
            .as_ref()
            .map_err(|error| format!("{error:?}"))?
            .start()
            .get(),
        116
    );
    assert!(matches!(
        location.offset_relocation().field,
        precision_coff::CoffRelocationField::Encoded {
            bits: 0xffff_fff0,
            ..
        }
    ));
    Ok(())
}

#[test]
fn every_nonpositive_symbol_domain_retains_its_actual_cause_and_original_targets()
-> Result<(), Box<dyn std::error::Error>> {
    for (value, domain) in [(0, 0_i16), (64, 0), (0, -1), (0, -2), (0, -5)] {
        let bytes = object(
            &LOCATION_RELOCATIONS,
            &[(value, domain), (0, domain)],
            (0, 0),
            8,
        );
        let ctx = context(ResourceBounds::default());
        let mut budget = PassBudget::new(&ctx);
        let material = CoffMaterial::parse(&bytes, &mut budget)?;
        let section = CodeViewCoffSection::parse(&material, SectionIndex(2), &mut budget)?
            .ok_or("missing section")?;
        let location = section
            .streams()
            .first()
            .ok_or("missing stream")?
            .procedures()
            .first()
            .ok_or("missing procedure")?
            .procedure()
            .as_ref()
            .map_err(|error| format!("{error:?}"))?
            .location()
            .as_ref()
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(location.offset_symbol().section_number.0, i32::from(domain));
        assert_eq!(location.offset_symbol().value, value);
        match (value, domain, location.code()) {
            (0, 0, Err(CodeViewCoffReadError::UndefinedSymbol { .. }))
            | (64, 0, Err(CodeViewCoffReadError::CommonSymbol { .. }))
            | (_, -1, Err(CodeViewCoffReadError::AbsoluteSymbol { .. }))
            | (_, -2, Err(CodeViewCoffReadError::DebugSymbol { .. }))
            | (_, -5, Err(CodeViewCoffReadError::InvalidSymbolSection { .. })) => {}
            _ => return Err("wrong original domain cause".into()),
        }
    }
    Ok(())
}

#[test]
fn missing_duplicate_overlapping_and_wrong_type_records_have_separate_causes()
-> Result<(), Box<dyn std::error::Error>> {
    let cases = [
        vec![LOCATION_RELOCATIONS[0]],
        vec![
            LOCATION_RELOCATIONS[0],
            LOCATION_RELOCATIONS[0],
            LOCATION_RELOCATIONS[1],
        ],
        vec![
            (43, 0, object::pe::IMAGE_REL_I386_DIR32),
            LOCATION_RELOCATIONS[0],
            LOCATION_RELOCATIONS[1],
        ],
        vec![
            (44, 0, object::pe::IMAGE_REL_I386_DIR32),
            LOCATION_RELOCATIONS[1],
        ],
    ];
    for (index, relocations) in cases.iter().enumerate() {
        let bytes = object(relocations, &[(16, 1), (0, 1)], (0, 0), 8);
        let ctx = context(ResourceBounds::default());
        let mut budget = PassBudget::new(&ctx);
        let material = CoffMaterial::parse(&bytes, &mut budget)?;
        let section = CodeViewCoffSection::parse(&material, SectionIndex(2), &mut budget)?
            .ok_or("missing section")?;
        let location = section
            .streams()
            .first()
            .ok_or("missing stream")?
            .procedures()
            .first()
            .ok_or("missing procedure")?
            .procedure()
            .as_ref()
            .map_err(|error| format!("{error:?}"))?
            .location();
        match (index, location) {
            (0, Err(CodeViewCoffReadError::MissingRelocation { .. }))
            | (1, Err(CodeViewCoffReadError::DuplicateRelocation { .. }))
            | (2, Err(CodeViewCoffReadError::OverlappingRelocation { .. }))
            | (3, Err(CodeViewCoffReadError::RelocationType { .. })) => {}
            _ => return Err("wrong original relocation cause".into()),
        }
    }
    Ok(())
}

#[test]
fn section_disagreement_nonzero_segment_addend_and_full_span_failure_remain_data()
-> Result<(), Box<dyn std::error::Error>> {
    for (case, symbols, addend, length) in [
        (0, [(16, 1_i16), (0, 2)], 0_u16, 8_u32),
        (1, [(16, 1), (0, 1)], 1, 8),
        (2, [(60, 1), (0, 1)], 0, 8),
        (3, [(16, 1), (0, 1)], 0, 0),
    ] {
        let bytes = object(&LOCATION_RELOCATIONS, &symbols, (0, addend), length);
        let ctx = context(ResourceBounds::default());
        let mut budget = PassBudget::new(&ctx);
        let material = CoffMaterial::parse(&bytes, &mut budget)?;
        let section = CodeViewCoffSection::parse(&material, SectionIndex(2), &mut budget)?
            .ok_or("missing section")?;
        let location = section
            .streams()
            .first()
            .ok_or("missing stream")?
            .procedures()
            .first()
            .ok_or("missing procedure")?
            .procedure()
            .as_ref()
            .map_err(|error| format!("{error:?}"))?
            .location()
            .as_ref()
            .map_err(|error| format!("{error:?}"))?
            .code();
        match (case, location) {
            (0, Err(CodeViewCoffReadError::TargetSections { .. }))
            | (1, Err(CodeViewCoffReadError::SegmentAddend { .. }))
            | (2, Err(CodeViewCoffReadError::CodeSpanOutsideBacking { .. }))
            | (3, Err(CodeViewCoffReadError::ZeroLength { .. })) => {}
            _ => return Err("wrong source span refusal".into()),
        }
    }
    Ok(())
}

#[test]
fn original_spent_memory_refuses_the_whole_section_instead_of_empty_success()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = object(&LOCATION_RELOCATIONS, &[(16, 1), (0, 1)], (0, 0), 8);
    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(1_048_576)
        .build();
    let ctx = context(bounds);
    let setup = context(ResourceBounds::default());
    let material = CoffMaterial::parse(&bytes, &mut PassBudget::new(&setup))?;
    assert!(
        CodeViewCoffSection::parse(&material, SectionIndex(2), &mut PassBudget::new(&ctx))?
            .is_some()
    );
    let mut budget = PassBudget::new(&ctx);
    assert!(matches!(
        budget.charge_payload(1_048_576),
        Err(precision_pass_host::PassStop::Bound(_))
    ));
    let prepaid = context(bounds);
    let mut budget = PassBudget::new(&prepaid);
    budget.charge_payload(1_048_576)?;
    assert!(matches!(
        CodeViewCoffSection::parse(&material, SectionIndex(2), &mut budget),
        Err(CodeViewCoffReadError::Stopped(_))
    ));
    Ok(())
}

#[test]
fn unsupported_machine_and_procedure_layout_keep_per_record_original_evidence()
-> Result<(), Box<dyn std::error::Error>> {
    for unsupported_machine in [false, true] {
        let mut bytes = object(&LOCATION_RELOCATIONS, &[(16, 1), (0, 1)], (0, 0), 8);
        if unsupported_machine {
            bytes
                .get_mut(..2)
                .ok_or("fixture machine")?
                .copy_from_slice(&object::pe::IMAGE_FILE_MACHINE_AMD64.0.to_le_bytes());
        } else {
            bytes
                .get_mut(178..180)
                .ok_or("fixture record kind")?
                .copy_from_slice(&0x0204_u16.to_le_bytes());
        }
        let ctx = context(ResourceBounds::default());
        let mut budget = PassBudget::new(&ctx);
        let material = CoffMaterial::parse(&bytes, &mut budget)?;
        let section = CodeViewCoffSection::parse(&material, SectionIndex(2), &mut budget)?
            .ok_or("missing section")?;
        let stream = section.streams().first().ok_or("missing stream")?;
        let outcome = stream.procedures().first().ok_or("missing procedure")?;
        assert_eq!(stream.records().len(), 2);
        assert_eq!(Some(outcome.symbol().raw), bytes.get(176..223));
        if unsupported_machine {
            assert!(matches!(
                outcome
                    .procedure()
                    .as_ref()
                    .map_err(|error| format!("{error:?}"))?
                    .location(),
                Err(CodeViewCoffReadError::Machine { .. })
            ));
        } else {
            assert!(matches!(
                outcome.procedure(),
                Err(CodeViewCoffReadError::CodeView(
                    precision_codeview::CodeViewReadError::UnsupportedProcedure { .. }
                ))
            ));
        }
    }
    Ok(())
}

#[test]
fn complete_empty_and_malformed_symbol_sections_remain_distinct()
-> Result<(), Box<dyn std::error::Error>> {
    let mut bytes = object(&LOCATION_RELOCATIONS, &[(16, 1), (0, 1)], (0, 0), 8);
    bytes
        .get_mut(76..80)
        .ok_or("fixture debug size")?
        .copy_from_slice(&12_u32.to_le_bytes());
    bytes
        .get_mut(84..88)
        .ok_or("fixture relocation pointer")?
        .copy_from_slice(&0_u32.to_le_bytes());
    bytes
        .get_mut(92..94)
        .ok_or("fixture relocation count")?
        .copy_from_slice(&0_u16.to_le_bytes());
    bytes
        .get_mut(172..176)
        .ok_or("fixture symbol payload size")?
        .copy_from_slice(&0_u32.to_le_bytes());
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget)?;
    let section = CodeViewCoffSection::parse(&material, SectionIndex(2), &mut budget)?
        .ok_or("missing section")?;
    let stream = section.streams().first().ok_or("missing empty stream")?;
    assert!(stream.records().is_empty());
    assert!(stream.procedures().is_empty());
    assert!(stream.scopes().diagnostics().is_empty());
    bytes
        .get_mut(76..80)
        .ok_or("fixture debug size")?
        .copy_from_slice(&3_u32.to_le_bytes());
    let mut other_budget = PassBudget::new(&ctx);
    let malformed = CoffMaterial::parse(&bytes, &mut other_budget)?;
    assert!(matches!(
        CodeViewCoffSection::parse(&malformed, SectionIndex(2), &mut other_budget),
        Err(CodeViewCoffReadError::CodeView(
            precision_codeview::CodeViewReadError::Signature { .. }
        ))
    ));
    Ok(())
}

#[test]
fn full_relocation_fields_and_executable_source_backing_are_required()
-> Result<(), Box<dyn std::error::Error>> {
    let mut truncated = LOCATION_RELOCATIONS;
    truncated[0].0 = 63;
    let bytes = object(&truncated, &[(16, 1), (0, 1)], (0, 0), 8);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget)?;
    assert!(matches!(
        CodeViewCoffSection::parse(&material, SectionIndex(2), &mut budget),
        Err(CodeViewCoffReadError::Coff(
            precision_coff::CoffReadError::RelocationFieldBacking { offset: 63, .. }
        ))
    ));
    for backing in [false, true] {
        let mut bytes = object(&LOCATION_RELOCATIONS, &[(16, 1), (0, 1)], (0, 0), 8);
        if backing {
            bytes
                .get_mut(40..44)
                .ok_or("fixture code pointer")?
                .copy_from_slice(&0_u32.to_le_bytes());
            bytes
                .get_mut(56..60)
                .ok_or("fixture uninitialized flags")?
                .copy_from_slice(&0x6000_0080_u32.to_le_bytes());
        } else {
            bytes
                .get_mut(56..60)
                .ok_or("fixture code flags")?
                .copy_from_slice(&0x4000_0020_u32.to_le_bytes());
        }
        let mut budget = PassBudget::new(&ctx);
        let material = CoffMaterial::parse(&bytes, &mut budget)?;
        let section = CodeViewCoffSection::parse(&material, SectionIndex(2), &mut budget)?
            .ok_or("missing section")?;
        let outcome = section
            .streams()
            .first()
            .ok_or("missing stream")?
            .procedures()
            .first()
            .ok_or("missing procedure")?;
        let code = outcome
            .procedure()
            .as_ref()
            .map_err(|error| format!("{error:?}"))?
            .location()
            .as_ref()
            .map_err(|error| format!("{error:?}"))?
            .code();
        assert!(
            matches!(
                (backing, code),
                (true, Err(CodeViewCoffReadError::CodeBacking { .. }))
                    | (false, Err(CodeViewCoffReadError::NonExecutable { .. }))
            ),
            "original backing case {backing}: {code:?}"
        );
    }
    Ok(())
}

#[test]
fn short_import_declarations_supply_no_embedded_object_section()
-> Result<(), Box<dyn std::error::Error>> {
    let mut bytes = vec![0; 20];
    bytes
        .get_mut(2..4)
        .ok_or("fixture import signature")?
        .copy_from_slice(&0xffff_u16.to_le_bytes());
    bytes
        .get_mut(6..8)
        .ok_or("fixture import machine")?
        .copy_from_slice(&object::pe::IMAGE_FILE_MACHINE_I386.0.to_le_bytes());
    bytes
        .get_mut(12..16)
        .ok_or("fixture import size")?
        .copy_from_slice(&9_u32.to_le_bytes());
    bytes
        .get_mut(18..20)
        .ok_or("fixture import flags")?
        .copy_from_slice(&8_u16.to_le_bytes());
    bytes.extend_from_slice(b"_s\0x.dll\0");
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget)?;
    assert!(material.import().is_some());
    assert!(CodeViewCoffSection::parse(&material, SectionIndex(1), &mut budget)?.is_none());
    Ok(())
}

const ENTRY_BUDGET_CAP: u64 = 4096;

#[test]
fn every_entry_budget_below_success_reports_the_stop_and_nothing_else()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = object(&LOCATION_RELOCATIONS, &[(16, 1), (0, 1)], (0, 0), 8);
    let setup = context(ResourceBounds::default());
    let material = CoffMaterial::parse(&bytes, &mut PassBudget::new(&setup))?;
    let mut stops = 0_u64;
    for entry_count in 0..ENTRY_BUDGET_CAP {
        let ctx = context(ResourceBounds::builder().entry_count(entry_count).build());
        match CodeViewCoffSection::parse(&material, SectionIndex(2), &mut PassBudget::new(&ctx)) {
            Ok(_) => return Ok(()),
            Err(CodeViewCoffReadError::Stopped(_)) => stops += 1,
            Err(other) => {
                return Err(format!("entry budget {entry_count} refused as {other:?}").into());
            }
        }
    }
    Err(format!("no entry budget below {ENTRY_BUDGET_CAP} completed after {stops} stops").into())
}
