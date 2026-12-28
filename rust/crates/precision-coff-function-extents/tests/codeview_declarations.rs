//! `CodeView` procedure declarations: a located procedure is a root with its declared length.

#[path = "support/pass_context.rs"]
mod pass_context;
#[path = "support/qualify.rs"]
mod qualify;
use precision_fixtures::DEBUG_CHARACTERISTICS;
#[path = "support/body_bytes.rs"]
mod body_bytes;

use body_bytes::body_bytes;
use object::SectionIndex;
use precision_binary_model::{FileOffset, StageAddress, StageRange};
use precision_claims::FunctionBody;
use precision_coff::CoffSectionOffset;
use precision_coff_flow::CoffFlowEdgeKind;
use precision_coff_function_extents::CoffWitnessRelation;
use precision_coff_function_extents::{
    CoffByteClass, CoffByteClassRange, CoffCodeViewRefusal, CoffDeclarationSource, CoffExtentCause,
    CoffExtentVerdict,
};
use precision_fixtures::{
    FixtureRelocation, FixtureSection, FixtureSectionName, FixtureSymbol, object, pad_to,
};
use qualify::qualify;

/// Characteristics of the `CodeView` symbol section.
/// Section number of the text section, which the procedures describe.
const TEXT_SECTION: i16 = 1;
/// Bytes of the text section, from a return at offset zero to a return at its end.
const TEXT_BYTES: usize = 64;
/// Bytes of the text section of the partitioned fixture, one span per procedure.
const SPANNED_TEXT_BYTES: usize = 16;
/// Section offset of the second span of the partitioned fixture, where its first span ends.
const PARTITION_SECOND_OFFSET: u32 = 8;
/// Byte offset inside the second span that the mutation changes.
const SECOND_SPAN_MUTATED_BYTE: u32 = 2;
/// Bytes of the `CodeView` signature that the corruption clears.
const SIGNATURE_BYTES: usize = 4;
/// Words of the procedure record before its length: parent, end and next, zero in these fixtures.
const PROCEDURE_CHAIN_WORDS: [u32; 3] = [0, 0, 0];
/// Words of the procedure record after its length: debug start and debug end, zero in these fixtures.
const PROCEDURE_DEBUG_WORDS: [u32; 2] = [0, 0];
/// Flags word of the procedure record, zero in these fixtures.
const PROCEDURE_FLAGS: u16 = 0;
/// The byte that ends the procedure record after its name.
const PROCEDURE_TAIL_BYTE: u8 = 0;
/// Bytes of the record kind word, which the record length counts.
const RECORD_KIND_BYTES: usize = 2;
/// Length of the end record, which holds its kind only.
const END_RECORD_LENGTH: u16 = 2;
/// Symbol index of the section definition that the relocations name.
const SECTION_SYMBOL_INDEX: u32 = 1;
/// Alignment of the `CodeView` section, in bytes.
const SECTION_ALIGNMENT: usize = 4;
/// Filler byte of the alignment.
const ALIGNMENT_FILL: u8 = 0;
/// File offset of the text section's raw bytes in the two-section fixtures.
const TEXT_RAW_POINTER: u64 = 100;
/// Raw near return.
const RET: u8 = 0xc3;
/// Padding byte of the fixtures.
const PADDING: u8 = 0x90;
/// `CodeView` signature of the symbol section.
const CODEVIEW_SIGNATURE: u32 = 4;
/// Subsection kind of the symbol records.
const SUBSECTION_SYMBOLS: u32 = 0xf1;
/// Kind of a global procedure record.
const S_GPROC32: u16 = 0x1110;
/// Kind of a scope terminator record.
const S_END: u16 = 0x0006;
/// Procedure type of the fixtures, which the walk does not use.
const PROCEDURE_TYPE: u32 = 0x1000;
/// Bytes of the subsection header that precedes the records.
const SUBSECTION_HEADER_BYTES: u32 = 8;
/// Bytes of a record header: its length and its kind.
const RECORD_HEADER_BYTES: u32 = 4;
/// Bytes of the procedure fields that precede the offset field of a global procedure record.
const PROCEDURE_OFFSET_FIELD: u32 = 28;
/// Bytes of the procedure fields that precede the segment field of a global procedure record.
const PROCEDURE_SEGMENT_FIELD: u32 = 32;
/// Bytes of the procedure name, a single character and its terminator.
const PROCEDURE_NAME: &[u8] = b"p\0";
/// Declared length of the first procedure of the fixtures.
const FIRST_LENGTH: u32 = 8;
/// Section offset of the second procedure of the two-procedure fixture.
const SECOND_OFFSET: u32 = 16;

/// One procedure of the symbol section: its text offset and its declared length.
struct Procedure {
    offset: u32,
    length: u32,
}

/// The `CodeView` symbol section bytes and its relocations, for the procedures in order.
fn symbol_section(procedures: &[Procedure]) -> (Vec<u8>, Vec<(u32, u32, u16)>) {
    let mut records = Vec::new();
    let mut relocations = Vec::new();
    for procedure in procedures {
        let record_start = CODEVIEW_SIGNATURE
            + SUBSECTION_HEADER_BYTES
            + u32::try_from(records.len()).unwrap_or(u32::MAX);
        let mut payload = Vec::new();
        for value in PROCEDURE_CHAIN_WORDS
            .into_iter()
            .chain([procedure.length])
            .chain(PROCEDURE_DEBUG_WORDS)
            .chain([PROCEDURE_TYPE])
        {
            payload.extend_from_slice(&value.to_le_bytes());
        }
        payload.extend_from_slice(&procedure.offset.to_le_bytes());
        payload.extend_from_slice(&PROCEDURE_FLAGS.to_le_bytes());
        payload.push(PROCEDURE_TAIL_BYTE);
        payload.extend_from_slice(PROCEDURE_NAME);
        let length = u16::try_from(payload.len() + RECORD_KIND_BYTES).unwrap_or(u16::MAX);
        records.extend_from_slice(&length.to_le_bytes());
        records.extend_from_slice(&S_GPROC32.to_le_bytes());
        records.extend_from_slice(&payload);
        records.extend_from_slice(&END_RECORD_LENGTH.to_le_bytes());
        records.extend_from_slice(&S_END.to_le_bytes());
        let field_base = record_start + RECORD_HEADER_BYTES;
        relocations.push((
            field_base + PROCEDURE_OFFSET_FIELD,
            SECTION_SYMBOL_INDEX,
            object::pe::IMAGE_REL_I386_SECREL.0,
        ));
        relocations.push((
            field_base + PROCEDURE_SEGMENT_FIELD,
            SECTION_SYMBOL_INDEX,
            object::pe::IMAGE_REL_I386_SECTION.0,
        ));
    }
    let mut bytes = CODEVIEW_SIGNATURE.to_le_bytes().to_vec();
    bytes.extend_from_slice(&SUBSECTION_SYMBOLS.to_le_bytes());
    bytes.extend_from_slice(
        &u32::try_from(records.len())
            .unwrap_or(u32::MAX)
            .to_le_bytes(),
    );
    bytes.extend_from_slice(&records);
    while !bytes.len().is_multiple_of(SECTION_ALIGNMENT) {
        bytes.push(ALIGNMENT_FILL);
    }
    (bytes, relocations)
}

/// An object with a text section of returns and a `CodeView` section describing its procedures.
fn codeview_object(procedures: &[Procedure]) -> Vec<u8> {
    codeview_object_with_text(&codeview_text(), procedures)
}

/// The text section bytes of `codeview_object`: a return at both ends, padding between.
fn codeview_text() -> Vec<u8> {
    let mut text = vec![PADDING; TEXT_BYTES];
    if let Some(first) = text.first_mut() {
        *first = RET;
    }
    if let Some(last) = text.last_mut() {
        *last = RET;
    }
    text
}

/// An object with the given text section bytes and a `CodeView` section describing its procedures.
fn codeview_object_with_text(text: &[u8], procedures: &[Procedure]) -> Vec<u8> {
    codeview_object_named(text, &[], (*b".debug$S").into(), procedures)
}

/// An object with the given text section bytes, its relocations, and a `CodeView` section of the given name.
fn codeview_object_named(
    text: &[u8],
    text_relocations: &[(u32, u32, u16)],
    debug_name: FixtureSectionName,
    procedures: &[Procedure],
) -> Vec<u8> {
    let (debug, debug_relocations) = symbol_section(procedures);
    let sections = [
        FixtureSection {
            name: (*b".text\0\0\0").into(),
            characteristics: precision_fixtures::TEXT_CHARACTERISTICS,
            bytes: text.to_vec(),
            relocations: text_relocations
                .iter()
                .map(|&(offset, symbol, typ)| FixtureRelocation {
                    offset,
                    typ,
                    symbol,
                })
                .collect(),
        },
        FixtureSection {
            name: debug_name,
            characteristics: DEBUG_CHARACTERISTICS,
            bytes: debug,
            relocations: debug_relocations
                .iter()
                .map(|&(offset, symbol, typ)| FixtureRelocation {
                    offset,
                    typ,
                    symbol,
                })
                .collect(),
        },
    ];
    let symbols = [
        FixtureSymbol::ExternalLabel {
            section: TEXT_SECTION,
            value: 0,
        },
        FixtureSymbol::ExternalLabel {
            section: TEXT_SECTION,
            value: 0,
        },
    ];
    object(&sections, &symbols)
}

#[test]
fn located_procedure_is_a_root_with_its_declared_length() -> Result<(), Box<dyn std::error::Error>>
{
    let bytes = codeview_object(&[Procedure {
        offset: 0,
        length: FIRST_LENGTH,
    }]);

    let output = qualify(&bytes)?;

    let [extent] = output.extents.as_slice() else {
        return Err("one procedure root".into());
    };
    assert_eq!(extent.witness.section, SectionIndex(1));
    assert_eq!(extent.entry, CoffSectionOffset::new(0));
    assert_eq!(extent.source, CoffDeclarationSource::CodeView);
    assert_eq!(extent.declared_length, Some(u64::from(FIRST_LENGTH)));
    assert!(matches!(
        extent.verdict,
        CoffExtentVerdict::Qualified { .. }
    ));
    assert_eq!(output.codeview_refusals.len(), 0);
    Ok(())
}

#[test]
fn two_located_procedures_refuse_only_for_the_unowned_final_return()
-> Result<(), Box<dyn std::error::Error>> {
    // Each procedure starts with a return, so no walk falls through the padding to the final return.
    let mut text = vec![PADDING; TEXT_BYTES];
    for offset in [0, usize::try_from(SECOND_OFFSET)?, TEXT_BYTES - 1] {
        if let Some(byte) = text.get_mut(offset) {
            *byte = RET;
        }
    }
    let bytes = codeview_object_with_text(
        &text,
        &[
            Procedure {
                offset: 0,
                length: FIRST_LENGTH,
            },
            Procedure {
                offset: SECOND_OFFSET,
                length: FIRST_LENGTH,
            },
        ],
    );

    let output = qualify(&bytes)?;

    // The fixture ends its section with a return that no span declares, so that byte alone is unowned.
    // The padding between the spans proves nothing refuses.
    let final_return = u32::try_from(TEXT_BYTES - 1)?;
    assert_eq!(output.extents.len(), 2);
    for extent in output.extents {
        let CoffExtentVerdict::Unqualified { causes, .. } = extent.verdict else {
            return Err(format!(
                "the unowned final return refuses both roots: {:?}",
                extent.verdict
            )
            .into());
        };
        assert_eq!(
            causes,
            vec![CoffExtentCause::UnclaimedSectionBytes {
                offset: CoffSectionOffset::new(final_return),
            }]
        );
    }
    Ok(())
}

/// Text bytes of a sixteen-byte section with a return at each procedure entry.
fn two_procedure_text() -> Vec<u8> {
    let mut text = vec![PADDING; SPANNED_TEXT_BYTES];
    for entry in [0, PARTITION_SECOND_OFFSET] {
        if let Some(byte) = text.get_mut(usize::try_from(entry).unwrap_or_default()) {
            *byte = RET;
        }
    }
    text
}

#[test]
fn spans_covering_the_section_partition_it_into_qualified_bodies()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = codeview_object_with_text(
        &two_procedure_text(),
        &[
            Procedure {
                offset: 0,
                length: FIRST_LENGTH,
            },
            Procedure {
                offset: PARTITION_SECOND_OFFSET,
                length: FIRST_LENGTH,
            },
        ],
    );

    let output = qualify(&bytes)?;

    let [first, second] = output.extents.as_slice() else {
        return Err("two partitioned roots".into());
    };
    let text_pointer = TEXT_RAW_POINTER;
    // Each root's classes cover its own span only: its instruction, then its declared unreached bytes.
    let span_classes = |start: u32| {
        vec![
            CoffByteClassRange {
                start: CoffSectionOffset::new(start),
                length: 1,
                class: CoffByteClass::Instruction,
            },
            CoffByteClassRange {
                start: CoffSectionOffset::new(start + 1),
                length: u64::from(FIRST_LENGTH - 1),
                class: CoffByteClass::DeclaredUnreached,
            },
        ]
    };
    let body = |offset: u64,
                classes: Vec<CoffByteClassRange>|
     -> Result<CoffExtentVerdict, Box<dyn std::error::Error>> {
        Ok(CoffExtentVerdict::Qualified {
            body: FunctionBody::new(vec![
                StageRange::new(
                    StageAddress::FileImage(FileOffset::new(text_pointer + offset)),
                    1,
                )?,
                StageRange::new(
                    StageAddress::FileImage(FileOffset::new(text_pointer + offset + 1)),
                    u64::from(FIRST_LENGTH - 1),
                )?,
            ])?,
            lower_bound: Vec::new(),
            tables: Vec::new(),
            references: Vec::new(),
            exits: Vec::new(),
            classes,
        })
    };
    assert_eq!(first.verdict, body(0, span_classes(0))?);
    assert_eq!(
        second.verdict,
        body(
            u64::from(PARTITION_SECOND_OFFSET),
            span_classes(PARTITION_SECOND_OFFSET)
        )?
    );
    Ok(())
}

/// Opcode of `inc eax`, a non-filler instruction byte that no walk reaches in the fixture.
const INC_EAX: u8 = 0x40;

/// Section offset of the byte between the two spans of the gap fixtures.
const GAP_OFFSET: u32 = 8;

/// Text of two spans with the byte at the gap set to `gap`: a return at each entry, padding after it.
fn gapped_text(gap: u8) -> Vec<u8> {
    let mut text = vec![PADDING; SPANNED_TEXT_BYTES];
    for entry in [0, GAP_OFFSET + 1] {
        if let Some(byte) = text.get_mut(usize::try_from(entry).unwrap_or_default()) {
            *byte = RET;
        }
    }
    if let Some(byte) = text.get_mut(usize::try_from(GAP_OFFSET).unwrap_or_default()) {
        *byte = gap;
    }
    text
}

/// The two-span object of the gap fixtures: the first span ends at the gap, the second starts after it.
fn gapped_object(gap: u8) -> Vec<u8> {
    codeview_object_with_text(
        &gapped_text(gap),
        &[
            Procedure {
                offset: 0,
                length: FIRST_LENGTH,
            },
            Procedure {
                offset: GAP_OFFSET + 1,
                length: FIRST_LENGTH - 1,
            },
        ],
    )
}

#[test]
fn filler_between_spans_is_proven_padding_and_refuses_nothing()
-> Result<(), Box<dyn std::error::Error>> {
    let output = qualify(&gapped_object(PADDING))?;

    for extent in &output.extents {
        assert!(
            matches!(extent.verdict, CoffExtentVerdict::Qualified { .. }),
            "padding outside every span refuses no root: {:?}",
            extent.verdict
        );
    }
    Ok(())
}

#[test]
fn unproven_byte_between_spans_refuses_every_root() -> Result<(), Box<dyn std::error::Error>> {
    let output = qualify(&gapped_object(INC_EAX))?;

    for extent in &output.extents {
        let CoffExtentVerdict::Unqualified { causes, .. } = &extent.verdict else {
            return Err(format!("an unowned byte refuses the root: {:?}", extent.verdict).into());
        };
        assert!(causes.contains(&CoffExtentCause::UnclaimedSectionBytes {
            offset: CoffSectionOffset::new(GAP_OFFSET),
        }));
    }
    Ok(())
}

#[test]
fn unreached_non_filler_bytes_inside_a_span_belong_to_its_body()
-> Result<(), Box<dyn std::error::Error>> {
    let mut text = vec![PADDING; SPANNED_TEXT_BYTES];
    for entry in [0, PARTITION_SECOND_OFFSET] {
        if let Some(byte) = text.get_mut(usize::try_from(entry).unwrap_or_default()) {
            *byte = RET;
        }
    }
    let unreached = usize::try_from(PARTITION_SECOND_OFFSET + 1)?;
    for byte in text
        .iter_mut()
        .skip(unreached)
        .take(SPANNED_TEXT_BYTES - unreached)
    {
        *byte = INC_EAX;
    }
    let bytes = codeview_object_with_text(
        &text,
        &[
            Procedure {
                offset: 0,
                length: FIRST_LENGTH,
            },
            Procedure {
                offset: PARTITION_SECOND_OFFSET,
                length: FIRST_LENGTH,
            },
        ],
    );

    let output = qualify(&bytes)?;

    let [_, second] = output.extents.as_slice() else {
        return Err("two partitioned roots".into());
    };
    let CoffExtentVerdict::Qualified { body, classes, .. } = &second.verdict else {
        return Err(format!(
            "declared unreached bytes do not refuse: {:?}",
            second.verdict
        )
        .into());
    };
    assert!(
        classes
            .iter()
            .any(|run| run.class == CoffByteClass::DeclaredUnreached
                && run.start == CoffSectionOffset::new(PARTITION_SECOND_OFFSET + 1))
    );
    let total: u64 = body.ranges().map(|range| range.length()).sum();
    assert_eq!(
        total,
        u64::from(FIRST_LENGTH),
        "the return and the unreached bytes are the body"
    );
    Ok(())
}

#[test]
fn filler_inside_a_span_is_declared_unreached_and_part_of_its_body()
-> Result<(), Box<dyn std::error::Error>> {
    // The padding bytes after the first return lie inside the first span, so they belong to its body.
    let output = qualify(&codeview_object_with_text(
        &two_procedure_text(),
        &[
            Procedure {
                offset: 0,
                length: FIRST_LENGTH,
            },
            Procedure {
                offset: PARTITION_SECOND_OFFSET,
                length: FIRST_LENGTH,
            },
        ],
    ))?;

    let [first, _] = output.extents.as_slice() else {
        return Err("two partitioned roots".into());
    };
    let CoffExtentVerdict::Qualified { body, classes, .. } = &first.verdict else {
        return Err(format!("filler inside a span refuses nothing: {:?}", first.verdict).into());
    };
    assert!(
        classes
            .iter()
            .any(|run| run.class == CoffByteClass::DeclaredUnreached
                && run.start == CoffSectionOffset::new(1)
                && run.length == u64::from(FIRST_LENGTH - 1)),
        "the filler bytes of the span are declared unreached: {classes:?}"
    );
    let total: u64 = body.ranges().map(|range| range.length()).sum();
    assert_eq!(total, u64::from(FIRST_LENGTH), "the span is its body");
    Ok(())
}

/// Section offset of the nested procedure of the containment fixture, inside its owner's span.
const NESTED_OFFSET: u32 = 8;

#[test]
fn nested_declared_root_is_a_secondary_entry_and_relation_of_its_owner()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = codeview_object(&[
        Procedure {
            offset: 0,
            length: SECOND_OFFSET,
        },
        Procedure {
            offset: NESTED_OFFSET,
            length: FIRST_LENGTH,
        },
    ]);

    let output = qualify(&bytes)?;

    let owner = output
        .extents
        .iter()
        .find(|extent| extent.entry == CoffSectionOffset::new(0))
        .ok_or("the owner root")?;
    let CoffExtentVerdict::Qualified { classes, .. } = &owner.verdict else {
        return Err(format!(
            "the owner is not refused by its nested root: {:?}",
            owner.verdict
        )
        .into());
    };
    assert!(
        classes
            .iter()
            .any(|run| run.class == CoffByteClass::Instruction
                && run.start == CoffSectionOffset::new(NESTED_OFFSET)),
        "the nested entry is walked as a secondary entry of its owner: {classes:?}"
    );
    assert!(
        owner
            .witness
            .relations
            .contains(&CoffWitnessRelation::NestedEntry {
                entry: CoffSectionOffset::new(NESTED_OFFSET),
            }),
        "the containment is a typed relation of the owner: {:?}",
        owner.witness.relations
    );
    let nested = output
        .extents
        .iter()
        .find(|extent| extent.entry == CoffSectionOffset::new(NESTED_OFFSET))
        .ok_or("the nested root")?;
    assert!(
        matches!(
            &nested.verdict,
            CoffExtentVerdict::Unqualified { causes, .. }
                if causes.contains(&CoffExtentCause::NestedDeclaredRoot {
                    owner: CoffSectionOffset::new(0),
                })
        ),
        "the nested root keeps its typed overlap cause: {:?}",
        nested.verdict
    );
    Ok(())
}

#[test]
fn jump_into_another_roots_span_is_a_dependent_cross_root_relation()
-> Result<(), Box<dyn std::error::Error>> {
    const SHORT_JUMP: [u8; 2] = [0xeb, 0x06];
    const SECOND_ENTRY: u32 = 8;
    let mut text = vec![PADDING; SPANNED_TEXT_BYTES];
    for (at, byte) in SHORT_JUMP.iter().enumerate() {
        if let Some(slot) = text.get_mut(at) {
            *slot = *byte;
        }
    }
    if let Some(slot) = text.get_mut(usize::try_from(SECOND_ENTRY).unwrap_or_default()) {
        *slot = RET;
    }
    let bytes = codeview_object_with_text(
        &text,
        &[
            Procedure {
                offset: 0,
                length: FIRST_LENGTH,
            },
            Procedure {
                offset: SECOND_ENTRY,
                length: FIRST_LENGTH,
            },
        ],
    );

    let output = qualify(&bytes)?;
    let first = output
        .extents
        .iter()
        .find(|extent| extent.entry == CoffSectionOffset::new(0))
        .ok_or("the first root")?;

    assert!(first.witness.dependent());
    assert!(
        first
            .witness
            .relations
            .contains(&CoffWitnessRelation::CrossRootEntry {
                from: CoffSectionOffset::new(0),
                target: CoffSectionOffset::new(SECOND_ENTRY),
                kind: CoffFlowEdgeKind::Branch,
            })
    );
    Ok(())
}

/// Opcode prefix of `jmp eax`, an indirect transfer that no walk resolves.
const JMP_EAX: [u8; 2] = [0xff, 0xe0];

/// Text of two spans where the first span begins with an unresolved `jmp eax`.
fn indirect_jump_text() -> Vec<u8> {
    let mut text = two_procedure_text();
    if let Some(bytes) = text.get_mut(0..JMP_EAX.len()) {
        bytes.copy_from_slice(&JMP_EAX);
    }
    text
}

#[test]
fn unresolved_transfer_in_a_partitioned_span_refuses_its_root()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = codeview_object_with_text(
        &indirect_jump_text(),
        &[
            Procedure {
                offset: 0,
                length: FIRST_LENGTH,
            },
            Procedure {
                offset: PARTITION_SECOND_OFFSET,
                length: FIRST_LENGTH,
            },
        ],
    );

    let output = qualify(&bytes)?;

    let [first, _] = output.extents.as_slice() else {
        return Err("two partitioned roots".into());
    };
    let CoffExtentVerdict::Unqualified { causes, .. } = &first.verdict else {
        return Err(format!(
            "an unresolved transfer keeps the partitioned root from qualifying: {:?}",
            first.verdict
        )
        .into());
    };
    assert!(
        causes.iter().any(|cause| matches!(
            cause,
            CoffExtentCause::LowerBound { offset, .. } if offset.get() == 0
        )),
        "the unresolved transfer is a cause at its offset: {causes:?}"
    );
    Ok(())
}

/// The class runs of a verdict, whichever way it resolved.
fn verdict_classes(verdict: &CoffExtentVerdict) -> &[CoffByteClassRange] {
    match verdict {
        CoffExtentVerdict::Qualified { classes, .. }
        | CoffExtentVerdict::Unqualified { classes, .. } => classes,
    }
}

/// Asserts that the runs begin at `start`, abut each other, and end at `end`.
fn assert_contiguous(runs: &[CoffByteClassRange], start: u64, end: u64) {
    let mut next = start;
    for run in runs {
        assert_eq!(u64::from(run.start.get()), next, "the runs abut: {runs:?}");
        next += run.length;
    }
    assert_eq!(next, end, "the runs cover [{start}, {end}): {runs:?}");
}

#[test]
fn every_byte_of_the_section_has_exactly_one_class() -> Result<(), Box<dyn std::error::Error>> {
    // The byte between the two spans is an unproven gap byte, which must still carry a class.
    let output = qualify(&gapped_object(INC_EAX))?;
    let section_bytes = u64::try_from(SPANNED_TEXT_BYTES)?;

    let [section] = output.sections.as_slice() else {
        return Err("one section holds the declared roots".into());
    };
    assert_contiguous(&section.classes, 0, section_bytes);
    assert!(
        section
            .classes
            .iter()
            .any(|run| run.class == CoffByteClass::Unclaimed
                && run.start == CoffSectionOffset::new(GAP_OFFSET)
                && run.length == 1),
        "the gap byte that no padding proves is unclaimed: {:?}",
        section.classes
    );
    for extent in &output.extents {
        let start = u64::from(extent.entry.get());
        let length = extent.declared_length.ok_or("the declared length")?;
        assert_contiguous(verdict_classes(&extent.verdict), start, start + length);
    }
    Ok(())
}

#[test]
fn corrupt_codeview_section_is_a_typed_refusal_with_its_source()
-> Result<(), Box<dyn std::error::Error>> {
    let mut bytes = codeview_object(&[Procedure {
        offset: 0,
        length: FIRST_LENGTH,
    }]);
    // The symbol section starts after the raw bytes of the text section; zeroing its signature refuses it.
    let debug_raw = usize::try_from(TEXT_RAW_POINTER)? + TEXT_BYTES;
    for byte in bytes.iter_mut().skip(debug_raw).take(SIGNATURE_BYTES) {
        *byte = 0;
    }

    let output = qualify(&bytes)?;

    let [refusal] = output.codeview_refusals.as_slice() else {
        return Err(format!("one refused section: {:?}", output.codeview_refusals).into());
    };
    assert!(
        matches!(refusal, CoffCodeViewRefusal::Section { section, .. } if *section == SectionIndex(2)),
        "the refusal names its section: {refusal:?}"
    );
    assert!(
        std::error::Error::source(refusal).is_some(),
        "the refusal keeps its typed source: {refusal:?}"
    );
    Ok(())
}

#[test]
fn a_long_name_that_only_starts_with_debug_s_declares_no_procedure()
-> Result<(), Box<dyn std::error::Error>> {
    let procedures = [Procedure {
        offset: 0,
        length: FIRST_LENGTH,
    }];
    let prefixed = codeview_object_named(
        &codeview_text(),
        &[],
        FixtureSectionName::StringTable(".debug$Sx".to_owned()),
        &procedures,
    );

    let output = qualify(&prefixed)?;

    assert!(
        output.codeview_refusals.is_empty(),
        "a section named .debug$Sx is not a CodeView section, so it is not refused"
    );
    assert!(
        output
            .extents
            .iter()
            .all(|extent| extent.source != CoffDeclarationSource::CodeView),
        "a section named .debug$Sx declares no procedure"
    );
    let exact = qualify(&codeview_object(&procedures))?;
    assert!(
        exact
            .extents
            .iter()
            .any(|extent| extent.source == CoffDeclarationSource::CodeView),
        "the exact name .debug$S declares its procedure"
    );
    Ok(())
}

/// Section offset of the dispatch jump in the partitioned fixture, whose table follows it.
const DISPATCH_OFFSET: u32 = 0;
/// Section offset of the table that the dispatch jump names, after its prefix and displacement.
const PARTITION_TABLE_OFFSET: u32 = 8;
/// Section offset of the displacement field of the dispatch partition.
const PARTITION_DISPLACEMENT_FIELD: u32 = 3;
/// Entries of the partition table.
const PARTITION_TABLE_ENTRIES: u32 = 4;
/// Bytes of one entry of the partition table.
const PARTITION_TABLE_ENTRY_BYTES: u32 = 4;
/// Entries of the partitioned fixture's table, each the section offset of one return.
const PARTITION_TABLE_TARGETS: [u32; 4] = [24, 28, 32, 36];
/// Declared length of the first root of the dispatch partition, which covers its table.
const DISPATCH_ROOT_LENGTH: u32 = 36;
/// Section offset and declared length of the second root of the dispatch partition.
const DISPATCH_SECOND_ROOT: u32 = 36;
const DISPATCH_SECOND_LENGTH: u32 = 4;
/// Bytes of the dispatch partition's section.
const DISPATCH_BYTES: usize = 40;

/// The section bytes of a dispatch jump through a table of four absolute entries, with returns at its targets.
fn dispatch_partition_text() -> Vec<u8> {
    let mut text = vec![0xff, 0x24, 0x85];
    text.extend_from_slice(&PARTITION_TABLE_OFFSET.to_le_bytes());
    pad_to(&mut text, PARTITION_TABLE_OFFSET as usize, PADDING);
    for target in PARTITION_TABLE_TARGETS {
        text.extend_from_slice(&target.to_le_bytes());
    }
    for target in PARTITION_TABLE_TARGETS {
        pad_to(&mut text, target as usize, PADDING);
        text.push(RET);
    }
    pad_to(&mut text, DISPATCH_BYTES, PADDING);
    text
}

/// The relocations of the dispatch partition: the displacement and every entry name the section symbol.
fn dispatch_partition_relocations() -> Vec<(u32, u32, u16)> {
    let displacement = PARTITION_DISPLACEMENT_FIELD;
    std::iter::once(displacement)
        .chain(
            (0..PARTITION_TABLE_ENTRIES)
                .map(|slot| PARTITION_TABLE_OFFSET + PARTITION_TABLE_ENTRY_BYTES * slot),
        )
        .map(|offset| (offset, 0, object::pe::IMAGE_REL_I386_DIR32.0))
        .collect()
}

#[test]
fn a_partitioned_root_body_contains_its_resolved_dispatch_table()
-> Result<(), Box<dyn std::error::Error>> {
    let text = dispatch_partition_text();
    let bytes = codeview_object_named(
        &text,
        &dispatch_partition_relocations(),
        (*b".debug$S").into(),
        &[
            Procedure {
                offset: DISPATCH_OFFSET,
                length: DISPATCH_ROOT_LENGTH,
            },
            Procedure {
                offset: DISPATCH_SECOND_ROOT,
                length: DISPATCH_SECOND_LENGTH,
            },
        ],
    );

    let output = qualify(&bytes)?;
    let first = output
        .extents
        .iter()
        .find(|extent| extent.entry.get() == DISPATCH_OFFSET)
        .ok_or("the dispatch root is declared")?;
    let CoffExtentVerdict::Qualified { body, .. } = &first.verdict else {
        return Err("the dispatch root is qualified".into());
    };
    let table = &text[PARTITION_TABLE_OFFSET as usize
        ..PARTITION_TABLE_OFFSET as usize
            + (PARTITION_TABLE_ENTRIES * PARTITION_TABLE_ENTRY_BYTES) as usize];
    let content = body_bytes(&bytes, body)?;
    assert!(
        content.windows(table.len()).any(|window| window == table),
        "the body of the dispatch root holds its resolved table"
    );
    Ok(())
}

/// The body bytes that a qualified verdict names, read from the object.
fn qualified_body_bytes(
    bytes: &[u8],
    extent: &precision_coff_function_extents::CoffFunctionExtent,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let CoffExtentVerdict::Qualified { body, .. } = &extent.verdict else {
        return Err("the root is qualified".into());
    };
    let mut content = Vec::new();
    for range in body.ranges() {
        let StageAddress::FileImage(start) = range.start() else {
            return Err("the body names file-image bytes".into());
        };
        let start = usize::try_from(start.get())?;
        let end = usize::try_from(range.end_exclusive())?;
        content.extend_from_slice(
            bytes
                .get(start..end)
                .ok_or("the range lies in the object")?,
        );
    }
    Ok(content)
}

#[test]
fn a_byte_inside_a_partitioned_span_changes_that_roots_body_content()
-> Result<(), Box<dyn std::error::Error>> {
    let spans = [
        Procedure {
            offset: 0,
            length: PARTITION_SECOND_OFFSET,
        },
        Procedure {
            offset: PARTITION_SECOND_OFFSET,
            length: PARTITION_SECOND_OFFSET,
        },
    ];
    let text = two_procedure_text();
    let mut mutated_text = text.clone();
    let slot = mutated_text
        .get_mut(usize::try_from(
            PARTITION_SECOND_OFFSET + SECOND_SPAN_MUTATED_BYTE,
        )?)
        .ok_or("the byte lies in the second span")?;
    *slot = INC_EAX;

    let original = codeview_object_with_text(&text, &spans);
    let changed = codeview_object_with_text(&mutated_text, &spans);
    let second = |bytes: &[u8]| -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let extents = qualify(bytes)?.extents;
        let extent = extents
            .iter()
            .find(|extent| extent.entry == CoffSectionOffset::new(PARTITION_SECOND_OFFSET))
            .ok_or("the second root is declared")?;
        qualified_body_bytes(bytes, extent)
    };

    assert_ne!(
        second(&original)?,
        second(&changed)?,
        "the byte of the second span is named by the body of its partitioned root"
    );
    Ok(())
}

#[test]
fn partition_verdicts_do_not_depend_on_the_order_of_their_procedures()
-> Result<(), Box<dyn std::error::Error>> {
    let text = two_procedure_text();
    let spans = |order: [u32; 2]| -> Vec<Procedure> {
        order
            .iter()
            .map(|&offset| Procedure {
                offset,
                length: FIRST_LENGTH,
            })
            .collect()
    };
    let forward = codeview_object_with_text(&text, &spans([0, PARTITION_SECOND_OFFSET]));
    let reversed = codeview_object_with_text(&text, &spans([PARTITION_SECOND_OFFSET, 0]));

    let mut forward_extents = qualify(&forward)?.extents;
    let mut reversed_extents = qualify(&reversed)?.extents;
    forward_extents.sort_by_key(|extent| extent.entry);
    reversed_extents.sort_by_key(|extent| extent.entry);

    let derived = |extents: &[precision_coff_function_extents::CoffFunctionExtent]| {
        extents
            .iter()
            .map(|extent| {
                (
                    extent.entry,
                    extent.source,
                    extent.declared_length,
                    extent.verdict.clone(),
                    extent.witness.section,
                    extent.witness.relations.clone(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(forward_extents.len(), 2, "both spans are declared");
    assert_eq!(derived(&forward_extents), derived(&reversed_extents));
    Ok(())
}
