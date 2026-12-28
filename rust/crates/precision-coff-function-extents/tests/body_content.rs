//! Body identity of a sole root: the bytes its body names change with each byte it owns.
//! A relocated call target names its relation.

mod support;

use precision_claims::FunctionBody;
use precision_coff::CoffSectionOffset;
use precision_coff_function_extents::{
    CoffByteClass, CoffExtentVerdict, CoffFunctionExtent, CoffWitnessRelation,
};
use precision_fixtures::DATA_CHARACTERISTICS;
use support::sole_extent;

#[path = "support/body_bytes.rs"]
mod body_bytes;
use body_bytes::body_bytes;

use precision_fixtures::{FixtureRelocation, FixtureSection, FixtureSymbol, object};

/// Section number of the text section.
const TEXT_SECTION: i16 = 1;
/// Bytes of the call opcode that precedes the call operand.
const CALL_OPCODE_BYTES: u32 = 1;
/// Bytes of the zero operand of the call of the exception frame.
const CALL_OPERAND_BYTES: usize = 4;
/// Length of the function of the exception frame, in bytes.
const FRAME_FUNCTION_BYTES: u32 = 24;
/// Section offset of the handler address field of the scope record.
const SCOPE_HANDLER_FIELD: u32 = 4;
/// Section number of the scope table section, which holds the scope records.
const SCOPE_TABLE_SECTION: i16 = 2;
/// Raw near call.
const CALL: u8 = 0xe8;
/// Raw near return.
const RET: u8 = 0xc3;
/// Padding byte of the fixtures.
const PADDING: u8 = 0x90;
/// Section offset of the padding byte that the mutation changes.
const PADDING_BYTE: usize = 4;
/// Characteristics of the initialized data section.
/// Section offset where the filter of the exception frame begins.
const FILTER_START: u32 = 8;
/// Length of the leading code of the exception frame object, in bytes: a return and padding up to the filter.
const FRAME_LEAD_BYTES: usize = 8;
/// Number of return bytes that close the code of the call test object.
const CALL_TEST_RETURNS: usize = 3;
/// Length of the function of the call test object, in bytes.
const CALL_TEST_FUNCTION_BYTES: u32 = 8;
/// Section offset where the handler of the exception frame begins.
const HANDLER_START: u32 = 16;
/// Symbol index of the filter label: the function symbol takes two slots with its auxiliary.
const FILTER_SYMBOL: u32 = 2;
/// Symbol index of the handler label of the exception frame.
const HANDLER_SYMBOL: u32 = 3;

fn text_section(bytes: Vec<u8>, relocations: Vec<FixtureRelocation>) -> FixtureSection {
    FixtureSection {
        name: (*b".text\0\0\0").into(),
        characteristics: precision_fixtures::TEXT_CHARACTERISTICS,
        bytes,
        relocations,
    }
}

/// The body of a qualified verdict, or the refusal when the verdict names no body.
fn qualified_body(
    extent: &CoffFunctionExtent,
) -> Result<&FunctionBody, Box<dyn std::error::Error>> {
    match &extent.verdict {
        CoffExtentVerdict::Qualified { body, .. } => Ok(body),
        CoffExtentVerdict::Unqualified { .. } => Err("the root is qualified".into()),
    }
}

/// A one-root section of the given code, with the root at offset zero.
fn one_root(code: Vec<u8>) -> Vec<u8> {
    let size = u32::try_from(code.len()).unwrap_or(u32::MAX);
    object(
        &[text_section(code, Vec::new())],
        &[FixtureSymbol::FunctionWithAuxiliary {
            section: TEXT_SECTION,
            value: 0,
            size,
        }],
    )
}

/// Mutating the byte at `offset` of a sole root's section changes the bytes its body names.
fn assert_byte_changes_body(
    code: Vec<u8>,
    offset: usize,
    replacement: u8,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut mutated = code.clone();
    let slot = mutated
        .get_mut(offset)
        .ok_or("the offset lies in the section")?;
    *slot = replacement;
    let original = one_root(code);
    let changed = one_root(mutated);

    let before = body_bytes(&original, qualified_body(&sole_extent(&original)?)?)?;
    let after = body_bytes(&changed, qualified_body(&sole_extent(&changed)?)?)?;

    assert_ne!(
        before, after,
        "the byte at offset {offset} is part of the body"
    );
    Ok(())
}

#[test]
fn a_padding_byte_mutation_changes_the_body_bytes() -> Result<(), Box<dyn std::error::Error>> {
    let mut code = vec![RET];
    code.resize(FRAME_LEAD_BYTES, PADDING);

    assert_byte_changes_body(code, PADDING_BYTE, 0x00)
}

/// The exception frame of the requirement: a root whose filter and handler are reached only through `.xdata`.
///
/// The filter at `FILTER_START` is a call of five bytes whose REL32 field names the handler's label.
/// The `.xdata` table holds the filter and handler addresses of one scope, as DIR32 fields of the section-local labels.
fn exception_frame_object(filter_byte: u8) -> Vec<u8> {
    let mut code = vec![RET];
    code.resize(usize::try_from(FILTER_START).unwrap_or(usize::MAX), PADDING);
    code.push(CALL);
    code.extend_from_slice(&[0; CALL_OPERAND_BYTES]);
    code.push(filter_byte);
    code.resize(
        usize::try_from(HANDLER_START).unwrap_or(usize::MAX),
        PADDING,
    );
    code.push(RET);
    code.resize(
        usize::try_from(FRAME_FUNCTION_BYTES).unwrap_or(usize::MAX),
        PADDING,
    );
    let scope_table = FixtureSection {
        name: (*b".xdata\0\0").into(),
        characteristics: DATA_CHARACTERISTICS,
        bytes: {
            let mut bytes = Vec::new();
            bytes.extend_from_slice(&0_u32.to_le_bytes());
            bytes.extend_from_slice(&0_u32.to_le_bytes());
            bytes
        },
        relocations: vec![
            FixtureRelocation {
                offset: 0,
                typ: object::pe::IMAGE_REL_I386_DIR32.0,
                symbol: FILTER_SYMBOL,
            },
            FixtureRelocation {
                offset: SCOPE_HANDLER_FIELD,
                typ: object::pe::IMAGE_REL_I386_DIR32.0,
                symbol: HANDLER_SYMBOL,
            },
        ],
    };
    object(
        &[
            text_section(
                code,
                vec![FixtureRelocation {
                    offset: FILTER_START + CALL_OPCODE_BYTES,
                    typ: object::pe::IMAGE_REL_I386_REL32.0,
                    symbol: HANDLER_SYMBOL,
                }],
            ),
            scope_table,
        ],
        &[
            FixtureSymbol::FunctionWithAuxiliary {
                section: TEXT_SECTION,
                value: 0,
                size: FRAME_FUNCTION_BYTES,
            },
            FixtureSymbol::Label {
                section: TEXT_SECTION,
                value: FILTER_START,
            },
            FixtureSymbol::Label {
                section: TEXT_SECTION,
                value: HANDLER_START,
            },
            FixtureSymbol::SectionDefinition {
                section: SCOPE_TABLE_SECTION,
                association: Some(TEXT_SECTION),
            },
        ],
    )
}

#[test]
fn a_filter_byte_mutation_changes_the_body_content_of_the_exception_frame()
-> Result<(), Box<dyn std::error::Error>> {
    let original = exception_frame_object(0x00);
    let mutated = exception_frame_object(0x01);

    let before = body_bytes(&original, qualified_body(&sole_extent(&original)?)?)?;
    let after = body_bytes(&mutated, qualified_body(&sole_extent(&mutated)?)?)?;

    assert_ne!(
        before, after,
        "the filter byte is part of the body of the root that its scope table reaches"
    );
    Ok(())
}

#[test]
fn a_scope_entry_reached_only_through_xdata_is_listed_as_a_relation()
-> Result<(), Box<dyn std::error::Error>> {
    let extent = sole_extent(&exception_frame_object(0x00))?;
    let CoffExtentVerdict::Qualified { classes, .. } = &extent.verdict else {
        return Err("the exception frame is qualified".into());
    };
    assert!(
        classes
            .iter()
            .any(|run| run.class == CoffByteClass::ExceptionEntry
                && run.start == CoffSectionOffset::new(FILTER_START)),
        "the filter of the frame is classed as an exception entry: {classes:?}"
    );
    assert!(
        extent
            .witness
            .relations
            .iter()
            .any(|relation| matches!(relation, CoffWitnessRelation::Call { .. })),
        "the relocated call inside the filter is listed: {:?}",
        extent.witness.relations
    );
    Ok(())
}

#[test]
fn a_rel32_target_change_changes_the_call_relation() -> Result<(), Box<dyn std::error::Error>> {
    const CALL_FIELD: u32 = 1;
    const FIRST_LABEL_SYMBOL: u32 = 2;
    const SECOND_LABEL_SYMBOL: u32 = 3;
    const FIRST_TARGET: u32 = 5;
    const SECOND_TARGET: u32 = 6;
    let mut code = vec![CALL];
    code.extend_from_slice(&[0; CALL_OPERAND_BYTES]);
    code.extend_from_slice(&[RET; CALL_TEST_RETURNS]);
    let relocated = |symbol: u32| {
        object(
            &[text_section(
                code.clone(),
                vec![FixtureRelocation {
                    offset: CALL_FIELD,
                    typ: object::pe::IMAGE_REL_I386_REL32.0,
                    symbol,
                }],
            )],
            &[
                FixtureSymbol::FunctionWithAuxiliary {
                    section: TEXT_SECTION,
                    value: 0,
                    size: CALL_TEST_FUNCTION_BYTES,
                },
                FixtureSymbol::Label {
                    section: TEXT_SECTION,
                    value: FIRST_TARGET,
                },
                FixtureSymbol::Label {
                    section: TEXT_SECTION,
                    value: SECOND_TARGET,
                },
            ],
        )
    };
    let call_relations =
        |bytes: &[u8]| -> Result<Vec<CoffWitnessRelation>, Box<dyn std::error::Error>> {
            Ok(sole_extent(bytes)?
                .witness
                .relations
                .into_iter()
                .filter(|relation| matches!(relation, CoffWitnessRelation::Call { .. }))
                .collect())
        };

    let first = call_relations(&relocated(FIRST_LABEL_SYMBOL))?;
    let second = call_relations(&relocated(SECOND_LABEL_SYMBOL))?;

    assert_eq!(first.len(), 1, "one call relation to the first label");
    assert_ne!(
        first, second,
        "the relocated target names the call relation"
    );
    Ok(())
}
