//! Dispatch jumps through relocated absolute tables: entries followed, conflicts and refusals kept.

use precision_coff::{CoffMaterial, CoffSectionOffset};
use precision_coff_flow::CoffCrossRootEntry;
use precision_coff_flow::{
    CoffFlowEdgeKind, CoffFlowError, CoffFlowIssue, CoffRootedFlow, CoffTableBound,
    CoffTableEndKind, CoffTableSegment, CoffTableStartKind, CoffTableUnresolved, walk_coff_section,
};
use precision_decoder_iced_x86::IcedDecoder;
use precision_pass_host::PassBudget;
use precision_resource_bounds::ResourceBounds;

mod support;

use object::SectionIndex;
use support::{context, object, object_with_addresses, object_with_symbol, object_with_symbols};

/// Section number of the executable section in the fixtures.
const TEXT_SECTION: i16 = 1;
/// Encoding of `jmp dword ptr [eax*4 + disp32]`, the displacement follows.
const DISPATCH_PREFIX: [u8; 3] = [0xff, 0x24, 0x85];
/// Section offset of the displacement field of the dispatch jump.
const DISPLACEMENT_FIELD: u32 = 3;
/// Section offset of the first table entry, which the dispatch displacement names.
const TABLE_START: u32 = 8;
/// Number of entries in the fixture table.
const ENTRY_COUNT: usize = 4;
/// Section offsets of the table entries, each a four-byte absolute field.
const ENTRY_FIELDS: [u32; ENTRY_COUNT] = [8, 12, 16, 20];
/// Section offsets of the four return instructions the entries name.
const TARGETS: [u32; ENTRY_COUNT] = [24, 28, 32, 36];
/// Bytes of the executable section, enough for the table and its targets.
const CODE_BYTES: usize = 40;
/// Raw near return.
const RET: u8 = 0xc3;
/// Padding byte of the fixtures, never reached.
const PADDING: u8 = 0x90;
/// Displacement of a dispatch whose target is no absolute field of the section.
const NO_FIELD_DISPLACEMENT: u32 = 0;

/// The section bytes: the dispatch jump, the table with the given stored addends, and the returns.
fn code_bytes(displacement: u32, addends: [u32; ENTRY_COUNT]) -> Vec<u8> {
    let mut code = Vec::with_capacity(CODE_BYTES);
    code.extend_from_slice(&DISPATCH_PREFIX);
    code.extend_from_slice(&displacement.to_le_bytes());
    code.push(PADDING);
    for addend in addends {
        code.extend_from_slice(&addend.to_le_bytes());
    }
    while code.len() < CODE_BYTES {
        let at = u32::try_from(code.len()).unwrap_or_default();
        code.push(if TARGETS.contains(&at) { RET } else { PADDING });
    }
    code
}

/// The dispatch object: the displacement and every table entry relocated against the section symbol.
fn dispatch_object(displacement: u32, addends: [u32; ENTRY_COUNT]) -> Vec<u8> {
    let code = code_bytes(displacement, addends);
    let mut relocations = vec![(DISPLACEMENT_FIELD, object::pe::IMAGE_REL_I386_DIR32.0)];
    relocations.extend(
        ENTRY_FIELDS
            .iter()
            .map(|field| (*field, object::pe::IMAGE_REL_I386_DIR32.0)),
    );
    object_with_symbol(&code, &relocations, None, TEXT_SECTION, 0)
}

fn walk_from_zero<'a, 'b, 'c>(
    material: &'a CoffMaterial<'b>,
    decoder: &'c IcedDecoder,
    budget: &mut PassBudget<'_>,
) -> Result<CoffRootedFlow<'a, 'b, 'c>, CoffFlowError> {
    walk_coff_section()
        .material(material)
        .decoder(decoder)
        .section(SectionIndex(1))
        .entry(CoffSectionOffset::new(0))
        .budget(budget)
        .call()
}

#[test]
fn dispatch_through_a_relocated_table_follows_every_entry() {
    let bytes = dispatch_object(TABLE_START, TARGETS);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();

    let flow = walk_from_zero(&material, &IcedDecoder, &mut budget).unwrap();

    let [table] = flow.tables.as_slice() else {
        panic!("one dispatch table, found {}", flow.tables.len());
    };
    assert_eq!(table.segment.start, CoffSectionOffset::new(TABLE_START));
    assert_eq!(table.segment.end, CoffSectionOffset::new(TABLE_START + 16));
    assert_eq!(table.segment.entry_count(), 4);
    assert_eq!(
        table.segment.start_kind,
        CoffTableStartKind::DestinationField
    );
    assert_eq!(table.segment.end_kind, CoffTableEndKind::RunEnd);
    assert_eq!(table.conflicts.len(), 0);
    let followed: Vec<u64> = flow
        .edges
        .iter()
        .filter(|edge| edge.kind == CoffFlowEdgeKind::TableEntry)
        .map(|edge| edge.target)
        .collect();
    assert_eq!(followed, TARGETS.map(u64::from).to_vec());
    assert_eq!(
        flow.instructions[&CoffSectionOffset::new(0)].issues.len(),
        0
    );
    for target in TARGETS {
        assert!(
            flow.instructions
                .contains_key(&CoffSectionOffset::new(target))
        );
    }
}

#[test]
fn dispatch_without_a_relocated_displacement_stays_unresolved() {
    let code = code_bytes(TABLE_START, TARGETS);
    let bytes = object(&code, &[]);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();

    let flow = walk_from_zero(&material, &IcedDecoder, &mut budget).unwrap();

    assert_eq!(flow.tables.len(), 0);
    assert!(
        flow.instructions[&CoffSectionOffset::new(0)]
            .issues
            .iter()
            .any(|issue| matches!(issue, CoffFlowIssue::UnresolvedTransfer { .. }))
    );
}

#[test]
fn dispatch_whose_destination_is_no_field_is_a_typed_refusal() {
    let bytes = dispatch_object(NO_FIELD_DISPLACEMENT, TARGETS);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();

    let flow = walk_from_zero(&material, &IcedDecoder, &mut budget).unwrap();

    assert_eq!(flow.tables.len(), 0);
    assert!(
        flow.instructions[&CoffSectionOffset::new(0)]
            .issues
            .contains(&CoffFlowIssue::UnresolvedTable {
                cause: CoffTableUnresolved::NoFieldAtDestination,
            })
    );
}

#[test]
fn a_table_entry_naming_its_own_table_is_a_conflict_not_a_bound() {
    let own_field = TABLE_START + 4;
    let bytes = dispatch_object(TABLE_START, [own_field, TARGETS[1], TARGETS[2], TARGETS[3]]);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();

    let flow = walk_from_zero(&material, &IcedDecoder, &mut budget).unwrap();

    let [table] = flow.tables.as_slice() else {
        panic!("one dispatch table, found {}", flow.tables.len());
    };
    assert_eq!(table.segment.entry_count(), 4);
    assert!(
        table
            .conflicts
            .contains(&CoffFlowIssue::TableEntryInsideInstruction {
                owner: CoffSectionOffset::new(own_field),
            })
    );
}

/// Section offset of the first table entry of the index range fixtures.
const INDEX_TABLE_START: u32 = 16;
/// Bytes of one table entry in the index range fixtures.
const ENTRY_BYTES: u32 = 4;
/// Index bound of the compare in the guarded fixtures, admitting `bound + 1` entries on the fallthrough.
const GUARD_BOUND: u8 = 3;
/// Entries admitted by the guard of the fixtures.
const ADMITTED_ENTRIES: u64 = 4;
/// Table entries of the fixtures whose segment matches the admitted range.
const INDEX_ENTRY_COUNT: u32 = 4;
/// Table entries of the fixture whose segment is one entry shorter than the admitted range.
const SHORT_ENTRY_COUNT: u32 = 3;
/// Mask of the and-form fixture, whose value plus one is a power of two.
const AND_MASK: u8 = 3;
/// Section offset just past the guard branch, which its relative displacement counts from.
const GUARD_END_OFFSET: u32 = 5;
/// Section offset of the displacement of the guarded dispatch.
const DISPATCH_FIELD: u32 = 8;
/// Encoding of `cmp eax, imm8`, followed by the immediate.
const CMP_EAX_IMM8: [u8; 2] = [0x83, 0xf8];
/// Encoding of `ja rel8`, followed by its displacement.
const JA_REL8: u8 = 0x77;
/// Encoding of `and eax, imm8`, followed by the immediate.
const AND_EAX_IMM8: [u8; 2] = [0x83, 0xe0];

/// The guarded dispatch: `cmp eax, bound; ja return; jmp [eax*4 + table]` with `entries` table entries.
fn guarded_object(entries: u32) -> Vec<u8> {
    let target = INDEX_TABLE_START + entries * ENTRY_BYTES + ENTRY_BYTES;
    let mut code = Vec::new();
    code.extend_from_slice(&CMP_EAX_IMM8);
    code.push(GUARD_BOUND);
    code.push(JA_REL8);
    let displacement = target - GUARD_END_OFFSET;
    code.push(u8::try_from(displacement).unwrap_or_default());
    code.extend_from_slice(&DISPATCH_PREFIX);
    code.extend_from_slice(&INDEX_TABLE_START.to_le_bytes());
    pad_to(&mut code, INDEX_TABLE_START);
    for _ in 0..entries {
        code.extend_from_slice(&target.to_le_bytes());
    }
    pad_to(&mut code, target);
    code.push(RET);
    let mut relocations = vec![(DISPATCH_FIELD, object::pe::IMAGE_REL_I386_DIR32.0)];
    relocations.extend((0..entries).map(|entry| {
        (
            INDEX_TABLE_START + entry * ENTRY_BYTES,
            object::pe::IMAGE_REL_I386_DIR32.0,
        )
    }));
    object_with_symbol(&code, &relocations, None, TEXT_SECTION, 0)
}

/// The masked dispatch: `and eax, mask; jmp [eax*4 + table]` with `entries` table entries.
fn masked_object(entries: u32) -> Vec<u8> {
    let target = INDEX_TABLE_START + entries * ENTRY_BYTES + ENTRY_BYTES;
    let mut code = Vec::new();
    code.extend_from_slice(&AND_EAX_IMM8);
    code.push(AND_MASK);
    code.extend_from_slice(&DISPATCH_PREFIX);
    code.extend_from_slice(&INDEX_TABLE_START.to_le_bytes());
    pad_to(&mut code, INDEX_TABLE_START);
    for _ in 0..entries {
        code.extend_from_slice(&target.to_le_bytes());
    }
    pad_to(&mut code, target);
    code.push(RET);
    let mut relocations = vec![(MASKED_DISPATCH_FIELD, object::pe::IMAGE_REL_I386_DIR32.0)];
    relocations.extend((0..entries).map(|entry| {
        (
            INDEX_TABLE_START + entry * ENTRY_BYTES,
            object::pe::IMAGE_REL_I386_DIR32.0,
        )
    }));
    object_with_symbol(&code, &relocations, None, TEXT_SECTION, 0)
}

/// Section offset of the displacement of the masked dispatch.
const MASKED_DISPATCH_FIELD: u32 = 6;

fn pad_to(code: &mut Vec<u8>, length: u32) {
    while u32::try_from(code.len()).unwrap_or_default() < length {
        code.push(PADDING);
    }
}

#[test]
fn guard_range_admits_the_segment_entries() -> Result<(), Box<dyn std::error::Error>> {
    let bytes = guarded_object(INDEX_ENTRY_COUNT);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget)?;
    let flow = walk_coff_section()
        .material(&material)
        .decoder(&IcedDecoder)
        .section(SectionIndex(1))
        .entry(CoffSectionOffset::new(0))
        .budget(&mut budget)
        .call()?;
    let [table] = flow.tables.as_slice() else {
        return Err("one dispatch table".into());
    };
    assert_eq!(
        table.bound,
        CoffTableBound::Range {
            count: ADMITTED_ENTRIES
        }
    );
    assert_eq!(table.conflicts.len(), 0);
    Ok(())
}

#[test]
fn guard_range_beyond_the_segment_is_a_conflict() -> Result<(), Box<dyn std::error::Error>> {
    let bytes = guarded_object(SHORT_ENTRY_COUNT);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget)?;
    let flow = walk_coff_section()
        .material(&material)
        .decoder(&IcedDecoder)
        .section(SectionIndex(1))
        .entry(CoffSectionOffset::new(0))
        .budget(&mut budget)
        .call()?;
    let [table] = flow.tables.as_slice() else {
        return Err("one dispatch table".into());
    };
    assert_eq!(
        table.bound,
        CoffTableBound::Range {
            count: ADMITTED_ENTRIES
        }
    );
    assert!(
        table
            .conflicts
            .contains(&CoffFlowIssue::TableIndexOutsideSegment {
                count: ADMITTED_ENTRIES,
            })
    );
    Ok(())
}

#[test]
fn mask_range_admits_the_segment_entries() -> Result<(), Box<dyn std::error::Error>> {
    let bytes = masked_object(INDEX_ENTRY_COUNT);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget)?;
    let flow = walk_coff_section()
        .material(&material)
        .decoder(&IcedDecoder)
        .section(SectionIndex(1))
        .entry(CoffSectionOffset::new(0))
        .budget(&mut budget)
        .call()?;
    let [table] = flow.tables.as_slice() else {
        return Err("one dispatch table".into());
    };
    assert_eq!(
        table.bound,
        CoffTableBound::Range {
            count: ADMITTED_ENTRIES
        }
    );
    assert_eq!(table.conflicts.len(), 0);
    Ok(())
}

#[test]
fn table_entry_reaching_another_roots_stop_is_a_cross_root_entry()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = dispatch_object(TABLE_START, TARGETS);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget)?;
    let first_target = CoffSectionOffset::new(TARGETS[0]);

    let flow = walk_coff_section()
        .material(&material)
        .decoder(&IcedDecoder)
        .section(SectionIndex(1))
        .entry(CoffSectionOffset::new(0))
        .stops(std::collections::BTreeSet::from([first_target]))
        .budget(&mut budget)
        .call()?;

    assert!(flow.cross_root_entries.contains(&CoffCrossRootEntry {
        from: CoffSectionOffset::new(0),
        target: first_target,
        kind: CoffFlowEdgeKind::TableEntry,
    }));
    assert!(
        !flow.instructions.contains_key(&first_target),
        "a stop offset is recorded, never walked"
    );
    Ok(())
}

#[test]
fn indexed_call_through_an_absolute_field_is_never_a_table()
-> Result<(), Box<dyn std::error::Error>> {
    let indexed_call = 0x14;
    let mut code = code_bytes(TABLE_START, TARGETS);
    code[1] = indexed_call;
    let mut relocations = vec![(DISPLACEMENT_FIELD, object::pe::IMAGE_REL_I386_DIR32.0)];
    relocations.extend(
        ENTRY_FIELDS
            .iter()
            .map(|field| (*field, object::pe::IMAGE_REL_I386_DIR32.0)),
    );
    let bytes = object_with_symbol(&code, &relocations, None, TEXT_SECTION, 0);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget)?;

    let flow = walk_from_zero(&material, &IcedDecoder, &mut budget)?;

    assert_eq!(flow.tables.len(), 0);
    assert!(
        flow.instructions[&CoffSectionOffset::new(0)]
            .issues
            .iter()
            .any(|issue| matches!(issue, CoffFlowIssue::RelocatedTransfer { .. }))
    );
    Ok(())
}

/// Section number of the executable section in the fixture.
const SHARED_TEXT_SECTION: i16 = 1;
/// Encoding of `jmp dword ptr [eax*4 + disp32]`, the displacement follows.
const SHARED_DISPATCH_PREFIX: [u8; 3] = [0xff, 0x24, 0x85];
/// Section offset of the first dispatch, whose displacement field is at three.
const SHARED_FIRST_DISPATCH: u32 = 0;
/// Section offset of the second dispatch, whose displacement field is at 0x23.
const SHARED_SECOND_DISPATCH: u32 = 0x20;
/// Section offset of the shared table.
const SHARED_TABLE_START: u32 = 0x40;
/// Entries of the shared table, each four bytes.
const SHARED_ENTRY_COUNT: u32 = 4;
/// Bytes of one table entry.
const SHARED_ENTRY_BYTES: u32 = 4;
/// Bias that the second dispatch adds to the table address, one entry further along.
const SHARED_SECOND_BIAS: u32 = 4;
/// Section offsets of the return instructions that the table entries name.
const SHARED_RETURN_START: u32 = 0x50;
/// Bytes of the section, enough for both dispatches, the table and its returns.
const SHARED_SECTION_BYTES: usize = 0x60;
/// Padding byte of the fixture.
const SHARED_PADDING: u8 = 0x90;
/// Raw near return.
const SHARED_RET: u8 = 0xc3;

/// Writes `bytes` into `code` from `at`, without slicing.
fn overwrite(code: &mut [u8], at: usize, bytes: &[u8]) {
    for (slot, byte) in code.iter_mut().skip(at).zip(bytes) {
        *slot = *byte;
    }
}

/// The section: two dispatches into the same table, the second biased by one entry, then the returns.
fn shared_object_bytes() -> Vec<u8> {
    let mut code = vec![SHARED_PADDING; SHARED_SECTION_BYTES];
    for (dispatch, displacement) in [
        (SHARED_FIRST_DISPATCH, SHARED_TABLE_START),
        (
            SHARED_SECOND_DISPATCH,
            SHARED_TABLE_START + SHARED_SECOND_BIAS,
        ),
    ] {
        let mut jump = SHARED_DISPATCH_PREFIX.to_vec();
        jump.extend_from_slice(&displacement.to_le_bytes());
        overwrite(
            &mut code,
            usize::try_from(dispatch).unwrap_or_default(),
            &jump,
        );
    }
    for entry in 0..SHARED_ENTRY_COUNT {
        let target = SHARED_RETURN_START + entry * SHARED_ENTRY_BYTES;
        overwrite(
            &mut code,
            usize::try_from(SHARED_TABLE_START + entry * SHARED_ENTRY_BYTES).unwrap_or_default(),
            &target.to_le_bytes(),
        );
        overwrite(
            &mut code,
            usize::try_from(target).unwrap_or_default(),
            &[SHARED_RET],
        );
    }
    code
}

/// Relocations of the displacement fields and of every table entry, all against the section symbol.
fn shared_relocations() -> Vec<(u32, u16)> {
    let mut shared_relocations = vec![
        (
            SHARED_FIRST_DISPATCH + 3,
            object::pe::IMAGE_REL_I386_DIR32.0,
        ),
        (
            SHARED_SECOND_DISPATCH + 3,
            object::pe::IMAGE_REL_I386_DIR32.0,
        ),
    ];
    shared_relocations.extend((0..SHARED_ENTRY_COUNT).map(|entry| {
        (
            SHARED_TABLE_START + entry * SHARED_ENTRY_BYTES,
            object::pe::IMAGE_REL_I386_DIR32.0,
        )
    }));
    shared_relocations
}

#[test]
fn differently_biased_dispatches_share_one_table_segment_from_either_entry()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = object_with_symbol(
        &shared_object_bytes(),
        &shared_relocations(),
        None,
        SHARED_TEXT_SECTION,
        0,
    );
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget)?;

    let segment_from = |entry: u32,
                        budget: &mut PassBudget<'_>|
     -> Result<Vec<CoffTableSegment>, Box<dyn std::error::Error>> {
        let flow = walk_coff_section()
            .material(&material)
            .decoder(&IcedDecoder)
            .section(SectionIndex(1))
            .entry(CoffSectionOffset::new(entry))
            .budget(budget)
            .call()?;
        assert!(
            flow.tables.iter().all(|table| table.conflicts.is_empty()),
            "no conflict from the biased dispatch: {:?}",
            flow.tables
        );
        Ok(flow.tables.iter().map(|table| table.segment).collect())
    };

    let from_first = segment_from(SHARED_FIRST_DISPATCH, &mut budget)?;
    let from_second = segment_from(SHARED_SECOND_DISPATCH, &mut budget)?;

    assert_eq!(from_first.len(), 1, "the first entry reads one table");
    assert_eq!(from_second.len(), 1, "the second entry reads one table");
    let span = |segments: &[CoffTableSegment]| {
        segments
            .iter()
            .map(|segment| {
                (
                    segment.start,
                    segment.end,
                    segment.start_kind,
                    segment.end_kind,
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        span(&from_first),
        span(&from_second),
        "either entry yields the same table span"
    );
    assert_eq!(
        from_first[0].start,
        CoffSectionOffset::new(SHARED_TABLE_START)
    );
    assert_eq!(from_first[0].entry_count(), SHARED_ENTRY_COUNT);
    Ok(())
}

/// The dispatch displacement, anchored at the last field of a four-entry run that a conditional edge reaches.
const LAST_FIELD_DISPLACEMENT: u32 = 0x1c;
/// Section offset of the dispatch that a conditional jump reaches, and of its displacement field.
const CONDITIONAL_DISPATCH: u32 = 2;
const CONDITIONAL_DISPLACEMENT_FIELD: u32 = 5;
/// Section offset of the four-entry run that the last-field dispatch names, and of its return instructions.
const LAST_FIELD_RUN: u32 = 0x10;
const LAST_FIELD_TARGETS: [u32; 4] = [0x20, 0x24, 0x28, 0x2c];

#[test]
fn a_dispatch_anchored_at_the_last_field_takes_the_whole_run_behind_a_conditional_edge()
-> Result<(), Box<dyn std::error::Error>> {
    let mut code = vec![PADDING; 0x30];
    overwrite(&mut code, 0, &[0x75, 0x00]);
    let mut jump = DISPATCH_PREFIX.to_vec();
    jump.extend_from_slice(&LAST_FIELD_DISPLACEMENT.to_le_bytes());
    overwrite(&mut code, usize::try_from(CONDITIONAL_DISPATCH)?, &jump);
    let mut relocations = vec![(
        CONDITIONAL_DISPLACEMENT_FIELD,
        object::pe::IMAGE_REL_I386_DIR32.0,
    )];
    for (field, target) in (LAST_FIELD_RUN..).step_by(4).zip(LAST_FIELD_TARGETS) {
        overwrite(&mut code, usize::try_from(field)?, &target.to_le_bytes());
        overwrite(&mut code, usize::try_from(target)?, &[RET]);
        relocations.push((field, object::pe::IMAGE_REL_I386_DIR32.0));
    }
    let bytes = object_with_symbol(&code, &relocations, None, TEXT_SECTION, 0);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget)?;

    let flow = walk_from_zero(&material, &IcedDecoder, &mut budget)?;

    let [table] = flow.tables.as_slice() else {
        return Err(format!("one dispatch table: {:?}", flow.tables).into());
    };
    assert_eq!(table.segment.start, CoffSectionOffset::new(LAST_FIELD_RUN));
    assert_eq!(table.segment.entry_count(), 4);
    assert_eq!(
        table.segment.start_kind,
        CoffTableStartKind::DestinationField
    );
    assert_eq!(table.segment.end_kind, CoffTableEndKind::RunEnd);
    assert_eq!(table.conflicts.len(), 0);
    Ok(())
}

/// Section offset of the dispatch of the split fixture, and of its displacement field.
const SPLIT_DISPATCH: u32 = 5;
const SPLIT_DISPLACEMENT_FIELD: u32 = 8;
/// Section offset of the first of two adjacent unlabeled tables, which form one run of fields.
const SPLIT_FIRST_TABLE: u32 = 0x10;
/// Entries that the guard of the split fixture admits: the compare bounds the index to two values.
const SPLIT_ADMITTED: u32 = 2;
/// Targets of the first table and of the adjacent second table, each a return instruction.
const SPLIT_FIRST_TARGETS: [u32; 4] = [0x40, 0x44, 0x48, 0x4c];
const SPLIT_SECOND_TARGETS: [u32; 4] = [0x50, 0x54, 0x58, 0x5c];

#[test]
fn a_range_bound_ends_an_unlabeled_table_before_the_next_table_of_the_run()
-> Result<(), Box<dyn std::error::Error>> {
    let mut code = vec![PADDING; 0x60];
    // cmp eax, 1; ja return; jmp [eax*4 + first table]
    overwrite(&mut code, 0, &[0x83, 0xf8, 0x01]);
    overwrite(&mut code, 3, &[0x77, 0x3b]);
    let mut jump = DISPATCH_PREFIX.to_vec();
    jump.extend_from_slice(&SPLIT_FIRST_TABLE.to_le_bytes());
    overwrite(&mut code, usize::try_from(SPLIT_DISPATCH)?, &jump);
    let mut relocations = vec![(SPLIT_DISPLACEMENT_FIELD, object::pe::IMAGE_REL_I386_DIR32.0)];
    for (field, target) in (SPLIT_FIRST_TABLE..).step_by(4).zip(
        SPLIT_FIRST_TARGETS
            .iter()
            .chain(SPLIT_SECOND_TARGETS.iter()),
    ) {
        overwrite(&mut code, usize::try_from(field)?, &target.to_le_bytes());
        overwrite(&mut code, usize::try_from(*target)?, &[RET]);
        relocations.push((field, object::pe::IMAGE_REL_I386_DIR32.0));
    }
    let bytes = object_with_symbol(&code, &relocations, None, TEXT_SECTION, 0);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget)?;

    let flow = walk_from_zero(&material, &IcedDecoder, &mut budget)?;

    let [table] = flow.tables.as_slice() else {
        return Err(format!("one dispatch table: {:?}", flow.tables).into());
    };
    assert_eq!(
        table.segment.start,
        CoffSectionOffset::new(SPLIT_FIRST_TABLE)
    );
    assert_eq!(table.segment.entry_count(), SPLIT_ADMITTED);
    assert_eq!(table.segment.end_kind, CoffTableEndKind::RangeBound);
    assert_eq!(
        table.bound,
        CoffTableBound::Range {
            count: u64::from(SPLIT_ADMITTED)
        }
    );
    assert_eq!(table.conflicts.len(), 0);
    let followed: Vec<u64> = flow
        .edges
        .iter()
        .filter(|edge| edge.kind == CoffFlowEdgeKind::TableEntry)
        .map(|edge| edge.target)
        .collect();
    assert_eq!(
        followed,
        SPLIT_FIRST_TARGETS[..usize::try_from(SPLIT_ADMITTED)?]
            .iter()
            .copied()
            .map(u64::from)
            .collect::<Vec<_>>(),
        "only the admitted entries are followed; the second table is not this dispatch's"
    );
    Ok(())
}

/// The nonzero section address of the table section in the refusal fixture.
const TABLE_SECTION_ADDRESS: u32 = 0x1000;

#[test]
fn a_nonzero_address_in_the_table_section_refuses_only_that_dispatch()
-> Result<(), Box<dyn std::error::Error>> {
    let mut code = vec![PADDING; 0x10];
    let mut jump = DISPATCH_PREFIX.to_vec();
    jump.extend_from_slice(&0u32.to_le_bytes());
    overwrite(&mut code, 0, &jump);
    let other = vec![PADDING; 0x10];
    let bytes = object_with_addresses(
        &code,
        &[(DISPLACEMENT_FIELD, object::pe::IMAGE_REL_I386_DIR32.0)],
        Some(&other),
        0,
        TABLE_SECTION_ADDRESS,
        2,
        0,
    );
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget)?;

    let flow = walk_from_zero(&material, &IcedDecoder, &mut budget)?;

    assert!(
        flow.tables.is_empty(),
        "no table is read from a nonzero section address"
    );
    assert!(
        flow.instructions[&CoffSectionOffset::new(0)]
            .issues
            .contains(&CoffFlowIssue::UnresolvedTable {
                cause: CoffTableUnresolved::NonzeroSectionAddress {
                    section: SectionIndex(2),
                    address: TABLE_SECTION_ADDRESS,
                },
            }),
        "the dispatch names its table as unresolved: {:?}",
        flow.instructions[&CoffSectionOffset::new(0)].issues
    );
    assert!(flow.refused.is_empty(), "no other fact is refused");
    Ok(())
}

/// The displacement of the biased fixture: the fourth field of the four-entry run, so the index reaches past it.
const BIASED_DISPLACEMENT: u32 = 0x1c;

#[test]
fn a_biased_index_range_that_reaches_past_the_run_is_a_typed_conflict()
-> Result<(), Box<dyn std::error::Error>> {
    let mut code = vec![PADDING; 0x30];
    overwrite(&mut code, 0, &[0x83, 0xf8, 0x01]);
    overwrite(&mut code, 3, &[0x77, 0x2b]);
    let mut jump = DISPATCH_PREFIX.to_vec();
    jump.extend_from_slice(&BIASED_DISPLACEMENT.to_le_bytes());
    overwrite(&mut code, 5, &jump);
    let mut relocations = vec![(8, object::pe::IMAGE_REL_I386_DIR32.0)];
    for (field, target) in (SPLIT_FIRST_TABLE..).step_by(4).zip(SPLIT_FIRST_TARGETS) {
        overwrite(&mut code, usize::try_from(field)?, &target.to_le_bytes());
        overwrite(&mut code, usize::try_from(target)?, &[RET]);
        relocations.push((field, object::pe::IMAGE_REL_I386_DIR32.0));
    }
    let bytes = object_with_symbol(&code, &relocations, None, TEXT_SECTION, 0);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget)?;

    let flow = walk_from_zero(&material, &IcedDecoder, &mut budget)?;

    let [table] = flow.tables.as_slice() else {
        return Err(format!("one dispatch table: {:?}", flow.tables).into());
    };
    assert_eq!(
        table.segment.end,
        CoffSectionOffset::new(SPLIT_FIRST_TABLE + 4 * 4)
    );
    assert_eq!(
        table.conflicts,
        vec![CoffFlowIssue::TableIndexOutsideSegment { count: 2 }],
        "the biased index reaches past the run"
    );
    Ok(())
}

/// Section offsets of the cross-dispatch fixture: the conditional jump, the refused and the read dispatch.
const CROSS_JUMP: u32 = 0;
const CROSS_REFUSED_DISPATCH: u32 = 2;
const CROSS_REFUSED_FIELD: u32 = 5;
const CROSS_READ_DISPATCH: u32 = 0x10;
const CROSS_READ_FIELD: u32 = 0x13;
/// Section offset of the table that the read dispatch names, and of its returns.
const CROSS_TABLE: u32 = 0x20;
const CROSS_RETURNS: [u32; 4] = [0x30, 0x34, 0x38, 0x3c];

#[test]
fn a_nonzero_address_refuses_only_the_dispatch_that_names_its_section()
-> Result<(), Box<dyn std::error::Error>> {
    let mut code = vec![PADDING; 0x40];
    // jne to the read dispatch; the fallthrough is the refused dispatch.
    overwrite(&mut code, usize::try_from(CROSS_JUMP)?, &[0x75, 0x0e]);
    let mut refused = DISPATCH_PREFIX.to_vec();
    refused.extend_from_slice(&0u32.to_le_bytes());
    overwrite(
        &mut code,
        usize::try_from(CROSS_REFUSED_DISPATCH)?,
        &refused,
    );
    let mut read = DISPATCH_PREFIX.to_vec();
    read.extend_from_slice(&CROSS_TABLE.to_le_bytes());
    overwrite(&mut code, usize::try_from(CROSS_READ_DISPATCH)?, &read);
    let mut relocations = vec![
        (CROSS_REFUSED_FIELD, object::pe::IMAGE_REL_I386_DIR32.0, 0),
        (CROSS_READ_FIELD, object::pe::IMAGE_REL_I386_DIR32.0, 1),
    ];
    for (field, target) in (CROSS_TABLE..).step_by(4).zip(CROSS_RETURNS) {
        overwrite(&mut code, usize::try_from(field)?, &target.to_le_bytes());
        overwrite(&mut code, usize::try_from(target)?, &[RET]);
        relocations.push((field, object::pe::IMAGE_REL_I386_DIR32.0, 1));
    }
    let other = vec![PADDING; 0x10];
    let bytes = object_with_symbols(
        &code,
        &relocations,
        Some(&other),
        0,
        TABLE_SECTION_ADDRESS,
        &[(2, 0), (1, 0)],
    );
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget)?;

    let flow = walk_from_zero(&material, &IcedDecoder, &mut budget)?;

    assert!(
        flow.instructions[&CoffSectionOffset::new(CROSS_REFUSED_DISPATCH)]
            .issues
            .contains(&CoffFlowIssue::UnresolvedTable {
                cause: CoffTableUnresolved::NonzeroSectionAddress {
                    section: SectionIndex(2),
                    address: TABLE_SECTION_ADDRESS,
                },
            }),
        "the dispatch that names the nonzero section is refused"
    );
    let [table] = flow.tables.as_slice() else {
        return Err(format!(
            "one table, from the zero-address section: {:?}",
            flow.tables
        )
        .into());
    };
    assert_eq!(table.from, CoffSectionOffset::new(CROSS_READ_DISPATCH));
    assert_eq!(table.segment.start, CoffSectionOffset::new(CROSS_TABLE));
    assert_eq!(table.segment.entry_count(), 4);
    let followed: Vec<u64> = flow
        .edges
        .iter()
        .filter(|edge| edge.kind == CoffFlowEdgeKind::TableEntry)
        .map(|edge| edge.target)
        .collect();
    assert_eq!(followed, CROSS_RETURNS.map(u64::from).to_vec());
    assert!(flow.refused.is_empty(), "no other fact is refused");
    Ok(())
}

/// Section offsets of the negated-index fixture, which has the shape of the memcpy dispatch.
/// The fixture holds a below-bound guard, then a negation of the index.
/// Then a dispatch anchors at the last field of an eight-entry table.
const NEGATED_COMPARE: u32 = 0;
const NEGATED_GUARD: u32 = 3;
const NEGATED_NEGATE: u32 = 8;
const NEGATED_DISPATCH: u32 = 10;
const NEGATED_FIELD: u32 = 13;
const NEGATED_TABLE: u32 = 0x20;
const NEGATED_ENTRIES: u32 = 8;
const NEGATED_RETURN_START: u32 = 0x50;

#[test]
fn a_negated_index_range_admits_the_run_downwards_from_its_anchor()
-> Result<(), Box<dyn std::error::Error>> {
    let mut code = vec![PADDING; 0x60];
    // cmp ecx, 8; jb negate; ret; negate: neg ecx; jmp [ecx*4 + table + 28]
    overwrite(
        &mut code,
        usize::try_from(NEGATED_COMPARE)?,
        &[0x83, 0xf9, 0x08],
    );
    overwrite(&mut code, usize::try_from(NEGATED_GUARD)?, &[0x72, 0x03]);
    overwrite(&mut code, 5, &[RET]);
    overwrite(&mut code, usize::try_from(NEGATED_NEGATE)?, &[0xf7, 0xd9]);
    let anchor = NEGATED_TABLE + (NEGATED_ENTRIES - 1) * ENTRY_BYTES;
    let mut dispatch = vec![0xff, 0x24, 0x8d];
    dispatch.extend_from_slice(&anchor.to_le_bytes());
    overwrite(&mut code, usize::try_from(NEGATED_DISPATCH)?, &dispatch);
    let mut relocations = vec![(NEGATED_FIELD, object::pe::IMAGE_REL_I386_DIR32.0)];
    for entry in 0..NEGATED_ENTRIES {
        let field = NEGATED_TABLE + entry * ENTRY_BYTES;
        let target = NEGATED_RETURN_START + entry * ENTRY_BYTES;
        overwrite(&mut code, usize::try_from(field)?, &target.to_le_bytes());
        overwrite(&mut code, usize::try_from(target)?, &[RET]);
        relocations.push((field, object::pe::IMAGE_REL_I386_DIR32.0));
    }
    let bytes = object_with_symbol(&code, &relocations, None, TEXT_SECTION, 0);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget)?;

    let flow = walk_from_zero(&material, &IcedDecoder, &mut budget)?;

    let [table] = flow.tables.as_slice() else {
        return Err(format!("one dispatch table: {:?}", flow.tables).into());
    };
    assert_eq!(
        table.bound,
        CoffTableBound::NegatedRange {
            count: u64::from(NEGATED_ENTRIES)
        }
    );
    assert_eq!(table.segment.start, CoffSectionOffset::new(NEGATED_TABLE));
    assert_eq!(table.segment.entry_count(), NEGATED_ENTRIES);
    assert_eq!(table.conflicts.len(), 0);
    let followed = flow
        .edges
        .iter()
        .filter(|edge| edge.kind == CoffFlowEdgeKind::TableEntry)
        .count();
    assert_eq!(followed, usize::try_from(NEGATED_ENTRIES)?);
    Ok(())
}
