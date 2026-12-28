//! Declared function roots: the sole-root proof, its causes, and the witness of every extent.

use object::SectionIndex;
use precision_binary_model::{FileOffset, InputIdentity, StageAddress, StageRange};
use precision_claims::FunctionBody;
use precision_coff::{CoffMaterial, CoffReadError, CoffSectionOffset};
use precision_coff_flow::CoffFlowExitDestination;
use precision_coff_function_extents::{
    CoffByteClass, CoffByteClassRange, CoffExitEvidence, CoffExtentCause, CoffExtentError,
    CoffExtentVerdict, CoffFunctionExtents, CoffObjectOrigin, CoffReferenceEvidence,
    CoffWitnessRelation, qualify_function_extents,
};
use precision_decoder_iced_x86::IcedDecoder;
use precision_fixtures::DATA_CHARACTERISTICS;
use precision_pass_host::{PassBudget, PassContext};
use precision_resource_bounds::ResourceBounds;

use precision_fixtures::{
    FixtureRelocation, FixtureSection, FixtureSymbol, object, short_import_object,
};

mod support;

use support::pass_context::context;
use support::{qualify, sole_extent};

/// Characteristics of the initialized data section.
/// Section number of the text section.
const TEXT_SECTION: i16 = 1;
/// Section number of the data section.
const DATA_SECTION: i16 = 2;
/// Bytes of the text section: one return and padding, with the root at offset zero.
const TEXT_BYTES: usize = 8;
/// Raw near return.
const RET: u8 = 0xc3;
/// Opcode of `push ebp`, a one-byte instruction that falls through.
const PUSH_EBP: u8 = 0x55;
/// Padding byte of the fixtures.
const PADDING: u8 = 0x90;
/// Section offset of the second instruction that no walk reaches.
const UNREACHED_OFFSET: u32 = 4;
/// Primary symbol index of the text function, the first symbol of every fixture.
const TEXT_FUNCTION_SYMBOL: u32 = 0;
/// Size of the declared function, its auxiliary total size.
const DECLARED_SIZE: u32 = 8;
/// Offset of the text section's raw bytes in a one-section object: file and section headers.
const ONE_SECTION_RAW_POINTER: u64 = 60;

fn text_bytes() -> Vec<u8> {
    let mut code = vec![PADDING; TEXT_BYTES];
    if let Some(first) = code.first_mut() {
        *first = RET;
    }
    code
}

fn text_section(relocations: Vec<FixtureRelocation>) -> FixtureSection {
    FixtureSection {
        name: (*b".text\0\0\0").into(),
        characteristics: precision_fixtures::TEXT_CHARACTERISTICS,
        bytes: text_bytes(),
        relocations,
    }
}

/// A text section whose bytes are given, with no relocations.
fn code_section(code: Vec<u8>) -> FixtureSection {
    FixtureSection {
        name: (*b".text\0\0\0").into(),
        characteristics: precision_fixtures::TEXT_CHARACTERISTICS,
        bytes: code,
        relocations: Vec::new(),
    }
}

fn text_function() -> FixtureSymbol {
    FixtureSymbol::FunctionWithAuxiliary {
        section: TEXT_SECTION,
        value: 0,
        size: DECLARED_SIZE,
    }
}

/// Zero-based archive position of the member that the fixture object stands for.
const ARCHIVE_ORDINAL: u64 = 3;

#[test]
fn sole_root_section_is_qualified_as_its_whole_body() -> Result<(), Box<dyn std::error::Error>> {
    let bytes = object(&[text_section(Vec::new())], &[text_function()]);

    let extent = sole_extent(&bytes)?;

    assert_eq!(extent.witness.section, SectionIndex(1));
    assert_eq!(extent.witness.object, InputIdentity::of_content(&bytes));
    let whole = StageRange::new(
        StageAddress::FileImage(FileOffset::new(ONE_SECTION_RAW_POINTER)),
        u64::try_from(TEXT_BYTES)?,
    )?;
    assert_eq!(
        extent.verdict,
        CoffExtentVerdict::Qualified {
            body: FunctionBody::new(vec![whole])?,
            lower_bound: Vec::new(),
            classes: vec![
                CoffByteClassRange {
                    start: CoffSectionOffset::new(0),
                    length: 1,
                    class: CoffByteClass::Instruction,
                },
                CoffByteClassRange {
                    start: CoffSectionOffset::new(1),
                    length: u64::try_from(TEXT_BYTES - 1)?,
                    class: CoffByteClass::Padding,
                },
            ],
            tables: Vec::new(),
            references: Vec::new(),
            exits: Vec::new(),
        }
    );
    Ok(())
}

#[test]
fn two_roots_in_one_section_have_no_sole_owner() -> Result<(), Box<dyn std::error::Error>> {
    let bytes = object(
        &[text_section(Vec::new())],
        &[
            text_function(),
            FixtureSymbol::FunctionWithAuxiliary {
                section: TEXT_SECTION,
                value: UNREACHED_OFFSET,
                size: DECLARED_SIZE,
            },
        ],
    );

    let extents = qualify(&bytes)?.extents;

    assert_eq!(extents.len(), 2);
    for extent in extents {
        assert_eq!(
            extent.verdict,
            CoffExtentVerdict::Unqualified {
                causes: vec![CoffExtentCause::NotSoleRoot { roots: 2 }],
                classes: Vec::new(),
                tables: Vec::new(),
                references: Vec::new(),
                exits: Vec::new(),
            }
        );
    }
    Ok(())
}

#[test]
fn declared_root_in_a_non_executable_section_is_its_own_cause()
-> Result<(), Box<dyn std::error::Error>> {
    let data = FixtureSection {
        name: (*b".data\0\0\0").into(),
        characteristics: DATA_CHARACTERISTICS,
        bytes: vec![PADDING; TEXT_BYTES],
        relocations: Vec::new(),
    };
    let bytes = object(
        &[data],
        &[FixtureSymbol::FunctionWithAuxiliary {
            section: 1,
            value: 0,
            size: DECLARED_SIZE,
        }],
    );

    let extent = sole_extent(&bytes)?;

    assert_eq!(
        extent.verdict,
        CoffExtentVerdict::Unqualified {
            causes: vec![CoffExtentCause::NonExecutableSection],
            classes: Vec::new(),
            tables: Vec::new(),
            references: Vec::new(),
            exits: Vec::new(),
        }
    );
    Ok(())
}

#[test]
fn a_sole_declared_root_in_a_non_executable_section_lists_no_class_runs()
-> Result<(), Box<dyn std::error::Error>> {
    let data = FixtureSection {
        name: (*b".data\0\0\0").into(),
        characteristics: DATA_CHARACTERISTICS,
        bytes: vec![PADDING; TEXT_BYTES],
        relocations: Vec::new(),
    };
    let bytes = object(
        &[data],
        &[FixtureSymbol::FunctionWithAuxiliary {
            section: 1,
            value: 0,
            size: DECLARED_SIZE,
        }],
    );

    let output = qualify(&bytes)?;

    assert!(
        output.sections.is_empty(),
        "a non-executable section has no class runs to list: {:?}",
        output.sections
    );
    Ok(())
}

#[test]
fn reference_into_an_unreached_offset_refuses_the_sole_root()
-> Result<(), Box<dyn std::error::Error>> {
    let reference = FixtureSection {
        name: (*b".data\0\0\0").into(),
        characteristics: DATA_CHARACTERISTICS,
        bytes: UNREACHED_OFFSET.to_le_bytes().to_vec(),
        relocations: vec![FixtureRelocation {
            offset: 0,
            typ: object::pe::IMAGE_REL_I386_DIR32.0,
            symbol: TEXT_FUNCTION_SYMBOL,
        }],
    };
    let bytes = object(
        &[text_section(Vec::new()), reference],
        &[
            text_function(),
            FixtureSymbol::Label {
                section: DATA_SECTION,
                value: 0,
            },
        ],
    );

    let extent = sole_extent(&bytes)?;

    let CoffExtentVerdict::Unqualified {
        causes, classes, ..
    } = extent.verdict
    else {
        return Err("an unreached reference refuses the sole root".into());
    };
    assert_eq!(
        causes,
        vec![CoffExtentCause::UnreachedReference {
            source: SectionIndex(2),
            ordinal: 0,
            target: CoffSectionOffset::new(UNREACHED_OFFSET),
        }]
    );
    assert_eq!(
        classes.first().map(|run| (run.start, run.class)),
        Some((CoffSectionOffset::new(0), CoffByteClass::Instruction)),
        "a refused root keeps the byte classes that its walk found"
    );
    Ok(())
}

#[test]
fn reference_to_the_declared_entry_keeps_the_sole_root_proof()
-> Result<(), Box<dyn std::error::Error>> {
    let reference = FixtureSection {
        name: (*b".data\0\0\0").into(),
        characteristics: DATA_CHARACTERISTICS,
        bytes: 0_u32.to_le_bytes().to_vec(),
        relocations: vec![FixtureRelocation {
            offset: 0,
            typ: object::pe::IMAGE_REL_I386_DIR32.0,
            symbol: TEXT_FUNCTION_SYMBOL,
        }],
    };
    let bytes = object(
        &[text_section(Vec::new()), reference],
        &[
            text_function(),
            FixtureSymbol::Label {
                section: DATA_SECTION,
                value: 0,
            },
        ],
    );

    let extent = sole_extent(&bytes)?;

    assert!(matches!(
        extent.verdict,
        CoffExtentVerdict::Qualified { .. }
    ));
    Ok(())
}

#[test]
fn function_typed_symbol_without_auxiliary_is_a_declared_root()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = object(
        &[text_section(Vec::new())],
        &[FixtureSymbol::FunctionTyped {
            section: TEXT_SECTION,
            value: 0,
        }],
    );

    let extent = sole_extent(&bytes)?;

    assert!(matches!(
        extent.verdict,
        CoffExtentVerdict::Qualified { .. }
    ));
    Ok(())
}

#[test]
fn plain_label_is_not_a_declared_root() -> Result<(), Box<dyn std::error::Error>> {
    let bytes = object(
        &[text_section(Vec::new())],
        &[FixtureSymbol::Label {
            section: TEXT_SECTION,
            value: 0,
        }],
    );

    assert_eq!(qualify(&bytes)?.extents.len(), 0);
    Ok(())
}

#[test]
fn unresolved_indirect_call_limits_coverage_without_refusing_the_owner()
-> Result<(), Box<dyn std::error::Error>> {
    let indirect_call = [0xff, 0xd0];
    let mut code = indirect_call.to_vec();
    code.push(RET);
    let bytes = object(&[code_section(code)], &[text_function()]);

    let extent = sole_extent(&bytes)?;

    let CoffExtentVerdict::Qualified { lower_bound, .. } = extent.verdict else {
        return Err("the sole root qualifies".into());
    };
    assert!(lower_bound.iter().any(|cause| matches!(
        cause,
        CoffExtentCause::LowerBound { offset, issue: Some(_) } if *offset == CoffSectionOffset::new(0)
    )));
    Ok(())
}

#[test]
fn branch_into_an_instruction_is_a_conflict_that_refuses_the_owner()
-> Result<(), Box<dyn std::error::Error>> {
    let move_immediate = [0xb8, 0x90, 0x90, 0x90, 0x90];
    let jump_into_immediate = [0xeb, 0xfc];
    let mut code = move_immediate.to_vec();
    code.extend_from_slice(&jump_into_immediate);
    code.push(RET);
    let bytes = object(&[code_section(code)], &[text_function()]);

    let extent = sole_extent(&bytes)?;

    let CoffExtentVerdict::Unqualified { causes, .. } = extent.verdict else {
        return Err("a conflict refuses the owner".into());
    };
    assert!(causes.iter().any(|cause| matches!(
        cause,
        CoffExtentCause::Conflict { offset, .. } if *offset == CoffSectionOffset::new(3)
    )));
    Ok(())
}

#[test]
fn exception_entry_of_an_associated_section_keeps_the_sole_root_proof()
-> Result<(), Box<dyn std::error::Error>> {
    const ASSOCIATED_SECTION: i16 = 2;
    const EXCEPTION_ENTRY: u32 = 4;
    let code = vec![RET, PADDING, PADDING, PADDING, RET];
    let exception_table = FixtureSection {
        name: (*b".xdata\0\0").into(),
        characteristics: DATA_CHARACTERISTICS,
        bytes: EXCEPTION_ENTRY.to_le_bytes().to_vec(),
        relocations: vec![FixtureRelocation {
            offset: 0,
            typ: object::pe::IMAGE_REL_I386_DIR32.0,
            symbol: TEXT_FUNCTION_SYMBOL,
        }],
    };
    let bytes = object(
        &[code_section(code), exception_table],
        &[
            text_function(),
            FixtureSymbol::SectionDefinition {
                section: ASSOCIATED_SECTION,
                association: Some(TEXT_SECTION),
            },
        ],
    );

    let extent = sole_extent(&bytes)?;

    let CoffExtentVerdict::Qualified { lower_bound, .. } = extent.verdict else {
        return Err("the exception entry keeps the sole root proof".into());
    };
    assert_eq!(
        lower_bound,
        vec![CoffExtentCause::UnverifiedExceptionEntry {
            source: SectionIndex(ASSOCIATED_SECTION as usize),
        }],
        "an associated table that no SEH3 runtime names is an unverified exception entry"
    );
    Ok(())
}

#[test]
fn same_section_call_is_listed_as_a_dependent_relation() -> Result<(), Box<dyn std::error::Error>> {
    const CALL_OPCODE: u8 = 0xe8;
    const CALL_TARGET: u32 = 5;
    let mut code = vec![CALL_OPCODE, 0, 0, 0, 0];
    code.push(RET);
    let bytes = object(&[code_section(code)], &[text_function()]);

    let extent = sole_extent(&bytes)?;

    assert!(extent.witness.dependent());
    assert!(
        extent
            .witness
            .relations
            .contains(&CoffWitnessRelation::Call {
                from: CoffSectionOffset::new(0),
                target: CoffSectionOffset::new(CALL_TARGET),
            })
    );
    Ok(())
}

#[test]
fn a_refused_budget_returns_no_partial_extents() -> Result<(), Box<dyn std::error::Error>> {
    let bytes = object(&[code_section(vec![RET])], &[text_function()]);
    let parse_ctx = context();
    let mut parse_budget = PassBudget::new(&parse_ctx);
    let material = CoffMaterial::parse(&bytes, &mut parse_budget)?;

    let bounds = ResourceBounds::builder().entry_count(1).build();
    let tight_ctx = precision_fixtures::checked_pass_context(
        &bounds,
        CoffFunctionExtents::resource_declarations(),
    );
    let mut tight_budget = PassBudget::new(&tight_ctx);
    let refused = qualify_function_extents(
        &material,
        &IcedDecoder,
        &CoffObjectOrigin::Standalone,
        &mut tight_budget,
    );

    assert!(
        refused.is_err(),
        "a budget of one entry refuses the qualification entirely"
    );
    Ok(())
}

#[test]
fn witness_names_the_archive_member_its_object_was_read_from()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = object(&[code_section(vec![RET])], &[text_function()]);
    let archive_bytes = b"!<arch>
fixture archive"
        .to_vec();
    let origin = CoffObjectOrigin::ArchiveMember {
        archive: InputIdentity::of_content(&archive_bytes),
        ordinal: ARCHIVE_ORDINAL,
    };
    let ctx = context();
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget)?;
    let mut budget = PassBudget::new(&ctx);
    let extents = qualify_function_extents(&material, &IcedDecoder, &origin, &mut budget)?.extents;

    let [extent] = extents.as_slice() else {
        return Err("one declared root".into());
    };
    assert_eq!(extent.witness.origin, origin);
    assert_eq!(extent.witness.object, InputIdentity::of_content(&bytes));
    Ok(())
}

/// Dispatch tables in writable sections, read by the walk and named by another reference.
mod mutable_dispatch_tables {
    use super::*;

    /// Characteristics of an initialized read-only data section.
    /// Characteristics of an initialized writable data section.
    const WRITABLE_DATA_CHARACTERISTICS: u32 = object::pe::IMAGE_SCN_CNT_INITIALIZED_DATA.0
        | object::pe::IMAGE_SCN_MEM_READ.0
        | object::pe::IMAGE_SCN_MEM_WRITE.0;
    /// One-based section number of the text section.
    const TEXT_SECTION: i16 = 1;
    /// One-based section number of the data section.
    const DATA_SECTION: i16 = 2;
    /// Symbol index of the declared function, which takes its auxiliary slot after it.
    const FUNCTION_SYMBOL: u32 = 0;
    /// Symbol index of the data label, after the two slots of the function.
    const DATA_LABEL: u32 = 2;
    /// Section offset of the byte map in the data section.
    const BYTE_MAP_START: u32 = 0;
    /// Section offset of the dword table in the data section.
    const TABLE_START: u32 = 8;
    /// Entries of the dword table.
    const ENTRIES: u32 = 4;
    /// Bytes of one dword table entry.
    const ENTRY_BYTES: u32 = 4;
    /// Section offset of the return instructions that the table entries name.
    const RETURN_START: u32 = 0x20;
    /// Index bound of the guarding compare.
    const GUARD_BOUND: u8 = 3;
    /// Encoding of `cmp ecx, imm8`, the immediate follows.
    const CMP_ECX_IMM8: [u8; 2] = [0x83, 0xf9];
    /// Encoding of `ja rel8`, the displacement follows.
    const JA_REL8: u8 = 0x77;
    /// Encoding of `mov eax, moffs32`, the absolute address follows.
    const LOAD_EAX_ABSOLUTE: u8 = 0xa1;
    /// Encoding of `movzx eax, byte [ecx + disp32]`, the displacement follows.
    const BYTE_LOAD: [u8; 3] = [0x0f, 0xb6, 0x81];
    /// Encoding of `jmp dword ptr [eax*4 + disp32]`, the displacement follows.
    const DISPATCH: [u8; 3] = [0xff, 0x24, 0x85];
    /// Length of the `ja rel8` instruction.
    const JA_LENGTH: u32 = 2;
    /// Section offset of the absolute read's displacement, after its one-byte opcode.
    const LOAD_FIELD_OFFSET: u32 = 1;
    /// Raw near return and padding byte.
    const RET: u8 = 0xc3;
    const PADDING: u8 = 0x90;

    fn context() -> PassContext {
        let bounds = ResourceBounds::default();
        precision_fixtures::checked_pass_context(
            &bounds,
            CoffFunctionExtents::resource_declarations(),
        )
    }

    fn reloc(offset: u32, symbol: u32) -> FixtureRelocation {
        FixtureRelocation {
            offset,
            typ: object::pe::IMAGE_REL_I386_DIR32.0,
            symbol,
        }
    }

    fn length_of(bytes: &[u8]) -> u32 {
        u32::try_from(bytes.len()).unwrap_or_default()
    }

    /// Text: an optional absolute read of the table, then the guarded byte-indexed dispatch, then the returns.
    fn text_bytes(second_read: bool) -> (Vec<u8>, Vec<FixtureRelocation>) {
        let mut code = Vec::new();
        let mut relocations = Vec::new();
        if second_read {
            code.push(LOAD_EAX_ABSOLUTE);
            relocations.push(reloc(LOAD_FIELD_OFFSET, DATA_LABEL));
            code.extend_from_slice(&(TABLE_START + ENTRY_BYTES).to_le_bytes());
        }
        code.extend_from_slice(&CMP_ECX_IMM8);
        code.push(GUARD_BOUND);
        let ja_start = length_of(&code);
        code.push(JA_REL8);
        code.push(u8::try_from(RETURN_START - (ja_start + JA_LENGTH)).unwrap_or_default());
        code.extend_from_slice(&BYTE_LOAD);
        relocations.push(reloc(length_of(&code), DATA_LABEL));
        code.extend_from_slice(&BYTE_MAP_START.to_le_bytes());
        code.extend_from_slice(&DISPATCH);
        relocations.push(reloc(length_of(&code), DATA_LABEL));
        code.extend_from_slice(&TABLE_START.to_le_bytes());
        while length_of(&code) < RETURN_START {
            code.push(PADDING);
        }
        code.extend(std::iter::repeat_n(
            RET,
            usize::try_from(ENTRIES).unwrap_or_default(),
        ));
        (code, relocations)
    }

    /// Data: the byte map, then the dword table whose entries name the return instructions.
    fn data_bytes() -> (Vec<u8>, Vec<FixtureRelocation>) {
        let mut data = vec![0, 1, 2, 3];
        while length_of(&data) < TABLE_START {
            data.push(PADDING);
        }
        let mut relocations = Vec::new();
        for entry in 0..ENTRIES {
            relocations.push(reloc(TABLE_START + entry * ENTRY_BYTES, FUNCTION_SYMBOL));
            data.extend_from_slice(&(RETURN_START + entry).to_le_bytes());
        }
        (data, relocations)
    }

    /// The causes of either verdict kind: the lower bounds of a qualified verdict, or every refusal cause.
    fn causes_of(verdict: &CoffExtentVerdict) -> Vec<CoffExtentCause> {
        match verdict {
            CoffExtentVerdict::Qualified { lower_bound, .. } => lower_bound.clone(),
            CoffExtentVerdict::Unqualified { causes, .. } => causes.clone(),
        }
    }

    /// The verdict of the declared function, with the data section characteristics and an optional second read.
    fn verdict_of(
        data_characteristics: u32,
        second_read: bool,
    ) -> Result<CoffExtentVerdict, Box<dyn std::error::Error>> {
        verdict_with_label(
            data_characteristics,
            second_read,
            FixtureSymbol::Label {
                section: DATA_SECTION,
                value: 0,
            },
        )
    }

    /// The verdict of the declared function, whose data table is named by `label`.
    fn verdict_with_label(
        data_characteristics: u32,
        second_read: bool,
        label: FixtureSymbol,
    ) -> Result<CoffExtentVerdict, Box<dyn std::error::Error>> {
        verdict_with_data(data_characteristics, second_read, label, data_bytes())
    }

    /// The verdict of the declared function, with the given data section bytes and their relocations.
    fn verdict_with_data(
        data_characteristics: u32,
        second_read: bool,
        label: FixtureSymbol,
        (data, data_relocations): (Vec<u8>, Vec<FixtureRelocation>),
    ) -> Result<CoffExtentVerdict, Box<dyn std::error::Error>> {
        let (text, text_relocations) = text_bytes(second_read);
        let bytes = object(
            &[
                FixtureSection {
                    name: (*b".text\0\0\0").into(),
                    characteristics: precision_fixtures::TEXT_CHARACTERISTICS,
                    bytes: text,
                    relocations: text_relocations,
                },
                FixtureSection {
                    name: (*b".data\0\0\0").into(),
                    characteristics: data_characteristics,
                    bytes: data,
                    relocations: data_relocations,
                },
            ],
            &[
                FixtureSymbol::FunctionWithAuxiliary {
                    section: TEXT_SECTION,
                    value: 0,
                    size: RETURN_START + ENTRIES,
                },
                label,
            ],
        );
        let ctx = context();
        let mut parse_budget = PassBudget::new(&ctx);
        let material = CoffMaterial::parse(&bytes, &mut parse_budget)?;
        let mut budget = PassBudget::new(&ctx);
        let origin = CoffObjectOrigin::ArchiveMember {
            archive: InputIdentity::of_content(&bytes),
            ordinal: 0,
        };
        let extents =
            qualify_function_extents(&material, &IcedDecoder, &origin, &mut budget)?.extents;
        let [extent] = extents.as_slice() else {
            return Err("one declared root".into());
        };
        Ok(extent.verdict.clone())
    }

    #[test]
    fn writable_table_read_only_by_its_dispatch_is_not_reported()
    -> Result<(), Box<dyn std::error::Error>> {
        let verdict = verdict_of(WRITABLE_DATA_CHARACTERISTICS, false)?;

        assert!(
            !causes_of(&verdict)
                .iter()
                .any(|cause| matches!(cause, CoffExtentCause::MutableDispatchTable { .. })),
            "{verdict:?}"
        );
        Ok(())
    }

    #[test]
    fn writable_table_with_a_second_reference_is_reported_as_a_lower_bound()
    -> Result<(), Box<dyn std::error::Error>> {
        let verdict = verdict_of(WRITABLE_DATA_CHARACTERISTICS, true)?;

        assert!(
            causes_of(&verdict).iter().any(|cause| matches!(
                cause,
                CoffExtentCause::MutableDispatchTable { source, section, .. }
                    if *source == SectionIndex(1) && *section == SectionIndex(2)
            )),
            "the second read names the writable table: {verdict:?}"
        );
        Ok(())
    }

    #[test]
    fn read_only_table_with_a_second_reference_is_not_reported()
    -> Result<(), Box<dyn std::error::Error>> {
        let verdict = verdict_of(DATA_CHARACTERISTICS, true)?;

        assert!(
            !causes_of(&verdict)
                .iter()
                .any(|cause| matches!(cause, CoffExtentCause::MutableDispatchTable { .. })),
            "{verdict:?}"
        );
        Ok(())
    }

    #[test]
    fn writable_table_with_an_external_covering_symbol_is_a_lower_bound()
    -> Result<(), Box<dyn std::error::Error>> {
        // The label that covers the table is external, so another object may rewrite the table.
        let verdict = verdict_with_label(
            WRITABLE_DATA_CHARACTERISTICS,
            false,
            FixtureSymbol::ExternalLabel {
                section: DATA_SECTION,
                value: 0,
            },
        )?;

        let CoffExtentVerdict::Qualified { lower_bound, .. } = &verdict else {
            return Err(format!("a lower bound keeps the root qualified: {verdict:?}").into());
        };
        assert!(
            lower_bound.iter().any(|cause| matches!(
                cause,
                CoffExtentCause::ExternalCoveringSymbol { section, .. } if *section == SectionIndex(2)
            )),
            "the external covering symbol limits coverage: {verdict:?}"
        );
        Ok(())
    }

    #[test]
    fn writable_table_whose_run_ends_at_a_foreign_field_is_a_lower_bound()
    -> Result<(), Box<dyn std::error::Error>> {
        // A four-byte relative field adjoins the last entry.
        // The table end is foreign and coverage stays a lower bound.
        let (mut data, mut relocations) = data_bytes();
        data.extend_from_slice(&[0; 4]);
        relocations.push(FixtureRelocation {
            offset: TABLE_START + ENTRIES * ENTRY_BYTES,
            typ: object::pe::IMAGE_REL_I386_REL32.0,
            symbol: FUNCTION_SYMBOL,
        });
        let verdict = verdict_with_data(
            WRITABLE_DATA_CHARACTERISTICS,
            false,
            FixtureSymbol::Label {
                section: DATA_SECTION,
                value: 0,
            },
            (data, relocations),
        )?;

        let CoffExtentVerdict::Qualified { lower_bound, .. } = &verdict else {
            return Err(format!("a lower bound keeps the root qualified: {verdict:?}").into());
        };
        assert!(
            lower_bound
                .iter()
                .any(|cause| matches!(cause, CoffExtentCause::ForeignFieldTableEnd { .. })),
            "the foreign field ends the table: {verdict:?}"
        );
        Ok(())
    }
}

#[test]
fn reached_reference_evidence_names_its_source_and_target() -> Result<(), Box<dyn std::error::Error>>
{
    let reference = FixtureSection {
        name: (*b".data\0\0\0").into(),
        characteristics: DATA_CHARACTERISTICS,
        bytes: 0u32.to_le_bytes().to_vec(),
        relocations: vec![FixtureRelocation {
            offset: 0,
            typ: object::pe::IMAGE_REL_I386_DIR32.0,
            symbol: TEXT_FUNCTION_SYMBOL,
        }],
    };
    let bytes = object(
        &[text_section(Vec::new()), reference],
        &[
            text_function(),
            FixtureSymbol::Label {
                section: DATA_SECTION,
                value: 0,
            },
        ],
    );

    let extent = sole_extent(&bytes)?;

    let CoffExtentVerdict::Qualified { references, .. } = extent.verdict else {
        return Err("a reference to the declared entry keeps the root".into());
    };
    assert_eq!(
        references,
        vec![CoffReferenceEvidence {
            source: SectionIndex(2),
            ordinal: 0,
            target: CoffSectionOffset::new(0),
            reached: true,
        }]
    );
    Ok(())
}

#[test]
fn unreached_reference_evidence_is_kept_on_the_refused_root()
-> Result<(), Box<dyn std::error::Error>> {
    let reference = FixtureSection {
        name: (*b".data\0\0\0").into(),
        characteristics: DATA_CHARACTERISTICS,
        bytes: UNREACHED_OFFSET.to_le_bytes().to_vec(),
        relocations: vec![FixtureRelocation {
            offset: 0,
            typ: object::pe::IMAGE_REL_I386_DIR32.0,
            symbol: TEXT_FUNCTION_SYMBOL,
        }],
    };
    let bytes = object(
        &[text_section(Vec::new()), reference],
        &[
            text_function(),
            FixtureSymbol::Label {
                section: DATA_SECTION,
                value: 0,
            },
        ],
    );

    let extent = sole_extent(&bytes)?;

    let CoffExtentVerdict::Unqualified { references, .. } = extent.verdict else {
        return Err("an unreached reference refuses the sole root".into());
    };
    assert_eq!(
        references,
        vec![CoffReferenceEvidence {
            source: SectionIndex(2),
            ordinal: 0,
            target: CoffSectionOffset::new(UNREACHED_OFFSET),
            reached: false,
        }]
    );
    Ok(())
}

#[test]
fn fallthrough_past_the_section_end_is_evidenced_as_an_exit()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = object(&[code_section(vec![PUSH_EBP])], &[text_function()]);

    let extent = sole_extent(&bytes)?;

    let CoffExtentVerdict::Qualified { exits, .. } = extent.verdict else {
        return Err("a fallthrough past the section end keeps the root".into());
    };
    assert_eq!(
        exits,
        vec![CoffExitEvidence {
            from: CoffSectionOffset::new(0),
            destination: CoffFlowExitDestination::SectionEnd,
        }]
    );
    Ok(())
}

#[test]
fn a_call_target_reached_only_through_its_call_is_classed_as_an_instruction()
-> Result<(), Box<dyn std::error::Error>> {
    const CALL_REL32: u8 = 0xe8;
    const CALL_TARGET_AFTER_RET: [u8; 4] = [0x01, 0x00, 0x00, 0x00];
    let mut code = vec![CALL_REL32];
    code.extend_from_slice(&CALL_TARGET_AFTER_RET);
    code.extend_from_slice(&[RET, RET]);
    let bytes = object(&[code_section(code)], &[text_function()]);

    let extent = sole_extent(&bytes)?;

    let CoffExtentVerdict::Qualified { classes, .. } = extent.verdict else {
        return Err("the sole root with a call qualifies".into());
    };
    let covers_target = classes.iter().any(|run| {
        run.class == CoffByteClass::Instruction
            && run.start.get() <= 6
            && u64::from(run.start.get()) + run.length > 6
    });
    assert!(
        covers_target,
        "the call target at 6 is an instruction of the owner: {classes:?}"
    );
    Ok(())
}

/// Machine field of a COFF file header and of a short import header.
const MACHINE_OFFSET: usize = 0;

fn admission_of(bytes: &[u8]) -> Result<CoffFunctionExtents, CoffExtentError> {
    let ctx = context();
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(bytes, &mut budget).map_err(CoffExtentError::from)?;
    qualify_function_extents(
        &material,
        &IcedDecoder,
        &CoffObjectOrigin::Standalone,
        &mut budget,
    )
}

/// One executable section holding a return, with a function symbol at its start.
fn one_return_object() -> Vec<u8> {
    object(
        &[FixtureSection {
            name: (*b".text\0\0\0").into(),
            characteristics: precision_fixtures::TEXT_CHARACTERISTICS,
            bytes: vec![RET],
            relocations: Vec::new(),
        }],
        &[FixtureSymbol::FunctionTyped {
            section: TEXT_SECTION,
            value: 0,
        }],
    )
}

#[test]
fn a_short_import_is_an_import_refusal_not_an_empty_success() {
    assert!(matches!(
        admission_of(&short_import_object()),
        Err(CoffExtentError::ImportMaterial)
    ));
}

#[test]
fn an_object_of_another_machine_is_one_machine_refusal() {
    let mut bytes = one_return_object();
    bytes[MACHINE_OFFSET..MACHINE_OFFSET + 2]
        .copy_from_slice(&object::pe::IMAGE_FILE_MACHINE_AMD64.0.to_le_bytes());

    assert!(matches!(
        admission_of(&bytes),
        Err(CoffExtentError::Machine { machine }) if machine == object::pe::Machine(object::pe::IMAGE_FILE_MACHINE_AMD64.0)
    ));
}

#[test]
fn an_i386_object_is_admitted_and_yields_its_declared_root() {
    let extents = admission_of(&one_return_object()).unwrap();

    assert_eq!(extents.extents.len(), 1);
}

/// Byte widths of the fields of a native archive member header, in the order they are written.
const ARCHIVE_NAME_BYTES: usize = 16;
const ARCHIVE_DATE_BYTES: usize = 12;
const ARCHIVE_OWNER_BYTES: usize = 6;
const ARCHIVE_MODE_BYTES: usize = 8;
const ARCHIVE_SIZE_BYTES: usize = 10;
/// The terminator that closes a native archive member header.
const ARCHIVE_HEADER_END: &[u8] = b"`\n";
/// Archive members are padded to an even length.
const ARCHIVE_ALIGNMENT: usize = 2;

/// One native archive member header: the name, the size, and the fixed zero date, owner and mode fields.
fn member_header(name: &str, size: usize) -> Vec<u8> {
    fn field(text: &str, width: usize) -> Vec<u8> {
        let mut bytes = text.as_bytes().to_vec();
        bytes.resize(width, b' ');
        bytes
    }
    let mut header = field(name, ARCHIVE_NAME_BYTES);
    header.extend(field("0", ARCHIVE_DATE_BYTES));
    header.extend(field("0", ARCHIVE_OWNER_BYTES));
    header.extend(field("0", ARCHIVE_OWNER_BYTES));
    header.extend(field("0", ARCHIVE_MODE_BYTES));
    header.extend(field(&size.to_string(), ARCHIVE_SIZE_BYTES));
    header.extend_from_slice(ARCHIVE_HEADER_END);
    header
}

#[test]
fn an_archive_origin_numbers_the_metadata_member_before_its_object()
-> Result<(), Box<dyn std::error::Error>> {
    let object_bytes = one_return_object();
    let mut archive_bytes = b"!<arch>\n".to_vec();
    archive_bytes.extend(member_header("/", 0));
    archive_bytes.extend(member_header("payload.obj/", object_bytes.len()));
    archive_bytes.extend(&object_bytes);
    if object_bytes.len() % ARCHIVE_ALIGNMENT == 1 {
        archive_bytes.push(b'\n');
    }
    let ctx = context();
    let mut budget = PassBudget::new(&ctx);
    let archive = precision_coff::CoffArchive::parse(&archive_bytes, &mut budget)?;
    let mut members = archive.members();
    let mut origins = Vec::new();
    while let Some(member) = members.next_member(&mut budget)? {
        if member.kind == precision_coff::CoffArchiveMemberKind::Member {
            origins.push(CoffObjectOrigin::of_archive_member(&member));
        }
    }

    assert_eq!(
        origins,
        vec![CoffObjectOrigin::ArchiveMember {
            archive: InputIdentity::of_content(&archive_bytes),
            ordinal: 1,
        }]
    );
    Ok(())
}

#[test]
fn a_stopped_pass_refuses_the_whole_material_without_extents()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = one_return_object();
    let parse_context = context();
    let mut parse_budget = PassBudget::new(&parse_context);
    let material = CoffMaterial::parse(&bytes, &mut parse_budget)?;
    let bounds = ResourceBounds::builder().pass_time_budget_ms(0).build();
    let stopped = precision_fixtures::checked_pass_context(
        &bounds,
        CoffFunctionExtents::resource_declarations(),
    );
    let mut budget = PassBudget::new(&stopped);

    let refused = qualify_function_extents(
        &material,
        &IcedDecoder,
        &CoffObjectOrigin::Standalone,
        &mut budget,
    );

    assert!(matches!(
        refused,
        Err(CoffExtentError::Source(CoffReadError::Stopped(_)))
    ));
    Ok(())
}

#[test]
fn unreached_reference_target_is_classed_as_a_data_reference()
-> Result<(), Box<dyn std::error::Error>> {
    let reference = FixtureSection {
        name: (*b".data\0\0\0").into(),
        characteristics: DATA_CHARACTERISTICS,
        bytes: UNREACHED_OFFSET.to_le_bytes().to_vec(),
        relocations: vec![FixtureRelocation {
            offset: 0,
            typ: object::pe::IMAGE_REL_I386_DIR32.0,
            symbol: TEXT_FUNCTION_SYMBOL,
        }],
    };
    let bytes = object(
        &[text_section(Vec::new()), reference],
        &[
            text_function(),
            FixtureSymbol::Label {
                section: DATA_SECTION,
                value: 0,
            },
        ],
    );

    let extent = sole_extent(&bytes)?;

    let CoffExtentVerdict::Unqualified { classes, .. } = extent.verdict else {
        return Err("an unreached reference refuses the sole root".into());
    };
    assert!(
        classes.contains(&CoffByteClassRange {
            start: CoffSectionOffset::new(UNREACHED_OFFSET),
            length: 1,
            class: CoffByteClass::DataReference,
        }),
        "the named byte is a data reference, found {classes:?}"
    );
    Ok(())
}
