//! Original `CodeView` framing, raw procedure domains and cumulative admission.

use ms_codeview::syms::SymKind;
use precision_binary_model::FileOffset;
use precision_codeview::{
    CodeViewDebugSection, CodeViewFormat, CodeViewProcedureReference, CodeViewReadError,
    CodeViewSubsectionKind,
};
use precision_pass_host::{PassBudget, PassContext};
use precision_resource_bounds::ResourceBounds;

fn context(bounds: ResourceBounds) -> PassContext {
    precision_fixtures::checked_pass_context(&bounds, CodeViewDebugSection::resource_declarations())
}

fn symbol(kind: SymKind, payload: &[u8]) -> Vec<u8> {
    let length = u16::try_from(payload.len() + size_of::<u16>()).unwrap_or(u16::MAX);
    let mut bytes = length.to_le_bytes().to_vec();
    bytes.extend_from_slice(&kind.0.to_le_bytes());
    bytes.extend_from_slice(payload);
    bytes
}

fn direct(signature: u32, payload: &[u8]) -> Vec<u8> {
    let mut bytes = signature.to_le_bytes().to_vec();
    bytes.extend_from_slice(payload);
    bytes
}

fn procedure(kind: SymKind, name: &[u8], pascal: bool) -> Vec<u8> {
    let mut payload = Vec::new();
    for field in [0_u32, 0xfeed_beef, 0, 42, 2, 40, 0x1007, 13] {
        payload.extend_from_slice(&field.to_le_bytes());
    }
    payload.extend_from_slice(&0_u16.to_le_bytes());
    payload.push(0x20);
    if pascal {
        payload.push(u8::try_from(name.len()).unwrap_or(u8::MAX));
    }
    payload.extend_from_slice(name);
    if !pascal {
        payload.push(0);
    }
    symbol(kind, &payload)
}

fn c13(kind: u32, payload: &[u8]) -> Vec<u8> {
    let mut bytes = direct(4, &kind.to_le_bytes());
    bytes.extend_from_slice(
        &u32::try_from(payload.len())
            .unwrap_or(u32::MAX)
            .to_le_bytes(),
    );
    bytes.extend_from_slice(payload);
    bytes.resize(12 + payload.len().next_multiple_of(4), 0xa5);
    bytes
}

#[test]
fn procedure_location_fields_keep_native_widths_bytes_and_original_positions()
-> Result<(), Box<dyn std::error::Error>> {
    for signature in [1_u32, 2, 4] {
        for (kind, pascal) in [
            (SymKind::S_GPROC32, false),
            (SymKind::S_LPROC32, false),
            (SymKind::S_GPROC32_ID, false),
            (SymKind::S_LPROC32_ID, false),
            (SymKind::S_LPROC32_DPC, false),
            (SymKind::S_LPROC32_DPC_ID, false),
            (SymKind::S_GPROC32_ST, true),
            (SymKind::S_LPROC32_ST, true),
        ] {
            let mut record = procedure(kind, b"field_name", pascal);
            record
                .get_mut(32..36)
                .ok_or("fixture offset field")?
                .copy_from_slice(&0x8000_0001_u32.to_le_bytes());
            record
                .get_mut(36..38)
                .ok_or("fixture segment field")?
                .copy_from_slice(&0xffff_u16.to_le_bytes());
            let bytes = if signature == 4 {
                c13(CodeViewSubsectionKind::SYMBOLS.0, &record)
            } else {
                direct(signature, &record)
            };
            let ctx = context(ResourceBounds::default());
            let mut budget = PassBudget::new(&ctx);
            let section = CodeViewDebugSection::parse(&bytes, FileOffset::new(100), &mut budget)?;
            let mut stream = if signature == 4 {
                let subsection = section
                    .subsections(&mut budget)?
                    .ok_or("missing subsections")?
                    .next_subsection(&mut budget)?
                    .ok_or("missing subsection")?;
                subsection.symbols(&mut budget)?.ok_or("missing symbols")?
            } else {
                section.symbols(&mut budget)?.ok_or("missing symbols")?
            };
            let decoded = stream
                .next_symbol(&mut budget)?
                .ok_or("missing symbol")?
                .procedure(&mut budget)?
                .ok_or("missing procedure")?;
            let fields = decoded.location_fields(&mut budget)?;
            let record_start = if signature == 4 { 112 } else { 104 };
            assert_eq!(fields.offset_position.get(), record_start + 32);
            assert_eq!(fields.segment_position.get(), record_start + 36);
            assert_eq!(fields.offset_bytes, 0x8000_0001_u32.to_le_bytes());
            assert_eq!(fields.segment_bytes, 0xffff_u16.to_le_bytes());
            assert_eq!(
                fields.offset_bytes,
                decoded
                    .symbol()
                    .raw
                    .get(32..36)
                    .ok_or("original offset span")?
            );
            assert_eq!(
                fields.segment_bytes,
                decoded
                    .symbol()
                    .raw
                    .get(36..38)
                    .ok_or("original segment span")?
            );
        }
    }
    Ok(())
}

#[test]
fn procedure_location_fields_refuse_file_overflow_and_spent_original_admission()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = direct(2, &procedure(SymKind::S_GPROC32, b"bounded", false));
    let ctx = context(ResourceBounds::builder().entry_count(5).build());
    let mut budget = PassBudget::new(&ctx);
    let section = CodeViewDebugSection::parse(&bytes, FileOffset::new(0), &mut budget)?;
    let mut symbol = section
        .symbols(&mut budget)?
        .ok_or("missing symbols")?
        .next_symbol(&mut budget)?
        .ok_or("missing symbol")?;
    let decoded = symbol.procedure(&mut budget)?.ok_or("missing procedure")?;
    assert!(decoded.location_fields(&mut budget).is_ok());
    assert!(matches!(
        decoded.location_fields(&mut budget),
        Err(CodeViewReadError::Stopped(_))
    ));
    let unlimited = context(ResourceBounds::default());
    let mut other_budget = PassBudget::new(&unlimited);
    symbol.offset = FileOffset::new(u64::MAX - 38);
    let boundary = symbol
        .procedure(&mut other_budget)?
        .ok_or("missing procedure")?;
    let fields = boundary.location_fields(&mut other_budget)?;
    assert_eq!(fields.segment_position.get(), u64::MAX - 2);
    symbol.offset = FileOffset::new(u64::MAX - 37);
    let overflow = symbol
        .procedure(&mut other_budget)?
        .ok_or("missing procedure")?;
    assert!(matches!(
        overflow.location_fields(&mut other_budget),
        Err(CodeViewReadError::SpanOverflow { .. })
    ));
    Ok(())
}

#[test]
fn raw_subsections_keep_original_positions_unknown_kinds_and_padding() {
    let bytes = c13(0x7777, b"abc");
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let section =
        CodeViewDebugSection::parse(&bytes, FileOffset::new(0x1000), &mut budget).unwrap();
    assert_eq!(section.bytes(), bytes);
    assert_eq!(section.format(), CodeViewFormat::C13);
    assert!(section.symbols(&mut budget).unwrap().is_none());
    let mut subsections = section.subsections(&mut budget).unwrap().unwrap();
    let subsection = subsections.next_subsection(&mut budget).unwrap().unwrap();
    assert_eq!(subsection.offset.get(), 0x1004);
    assert_eq!(subsection.payload_offset.get(), 0x100c);
    assert_eq!(subsection.kind.0, 0x7777);
    assert_eq!(subsection.payload, b"abc");
    assert_eq!(subsection.padding, [0xa5]);
    assert_eq!(subsection.raw.len(), 11);
    assert!(subsections.next_subsection(&mut budget).unwrap().is_none());
}

#[test]
fn ignored_symbol_subsections_retain_bytes_without_interpreting_them() {
    let bytes = c13(
        CodeViewSubsectionKind::SYMBOLS.0 | CodeViewSubsectionKind::IGNORE,
        b"not a symbol stream",
    );
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let section = CodeViewDebugSection::parse(&bytes, FileOffset::new(0), &mut budget).unwrap();
    let subsection = section
        .subsections(&mut budget)
        .unwrap()
        .unwrap()
        .next_subsection(&mut budget)
        .unwrap()
        .unwrap();
    assert!(subsection.kind.is_ignored());
    assert_eq!(subsection.payload, b"not a symbol stream");
    assert!(subsection.symbols(&mut budget).unwrap().is_none());
}

#[test]
fn modern_procedure_type_and_item_domains_preserve_the_same_raw_bits() {
    let ctx = context(ResourceBounds::default());
    for (kind, item) in [
        (SymKind::S_GPROC32, false),
        (SymKind::S_LPROC32, false),
        (SymKind::S_GPROC32_ID, true),
        (SymKind::S_LPROC32_ID, true),
        (SymKind::S_LPROC32_DPC, false),
        (SymKind::S_LPROC32_DPC_ID, true),
    ] {
        let bytes = c13(
            CodeViewSubsectionKind::SYMBOLS.0,
            &procedure(kind, b"raw\xffname", false),
        );
        let mut budget = PassBudget::new(&ctx);
        let section =
            CodeViewDebugSection::parse(&bytes, FileOffset::new(100), &mut budget).unwrap();
        let subsection = section
            .subsections(&mut budget)
            .unwrap()
            .unwrap()
            .next_subsection(&mut budget)
            .unwrap()
            .unwrap();
        let record = subsection
            .symbols(&mut budget)
            .unwrap()
            .unwrap()
            .next_symbol(&mut budget)
            .unwrap()
            .unwrap();
        let parsed = record.procedure(&mut budget).unwrap().unwrap();
        assert_eq!(parsed.name(), b"raw\xffname");
        assert_eq!(parsed.fixed().proc_len.get(), 42);
        assert_eq!(parsed.fixed().offset_segment.segment.get(), 0);
        assert_eq!(parsed.fixed().offset_segment.offset.get(), 13);
        assert_eq!(parsed.fixed().p_end.get(), 0xfeed_beef);
        assert_eq!(parsed.symbol().offset.get(), 112);
        assert_eq!(parsed.symbol().kind, kind);
        match parsed.reference() {
            CodeViewProcedureReference::Type(index) => {
                assert!(!item);
                assert_eq!(index.0, 0x1007);
            }
            CodeViewProcedureReference::Item(index) => {
                assert!(item);
                assert_eq!(index.0, 0x1007);
            }
        }
    }
}

#[test]
fn historical_length_prefixed_procedures_preserve_original_names() {
    let ctx = context(ResourceBounds::default());
    for kind in [SymKind::S_GPROC32_ST, SymKind::S_LPROC32_ST] {
        let bytes = direct(2, &procedure(kind, b"legacy\xff", true));
        let mut budget = PassBudget::new(&ctx);
        let section =
            CodeViewDebugSection::parse(&bytes, FileOffset::new(100), &mut budget).unwrap();
        assert_eq!(section.format(), CodeViewFormat::C11);
        assert!(section.subsections(&mut budget).unwrap().is_none());
        let record = section
            .symbols(&mut budget)
            .unwrap()
            .unwrap()
            .next_symbol(&mut budget)
            .unwrap()
            .unwrap();
        assert_eq!(record.offset.get(), 104);
        let parsed = record.procedure(&mut budget).unwrap().unwrap();
        assert_eq!(parsed.name(), b"legacy\xff");
        assert_eq!(parsed.fixed().proc_len.get(), 42);
        assert!(matches!(
            parsed.reference(),
            CodeViewProcedureReference::Type(_)
        ));
    }
}

#[test]
fn unknown_symbols_and_complete_empty_streams_remain_distinct_from_malformed_tails() {
    let ctx = context(ResourceBounds::default());
    let bytes = direct(1, &symbol(SymKind(0x7777), b"xyz"));
    let mut budget = PassBudget::new(&ctx);
    let section = CodeViewDebugSection::parse(&bytes, FileOffset::new(0), &mut budget).unwrap();
    let mut symbols = section.symbols(&mut budget).unwrap().unwrap();
    let record = symbols.next_symbol(&mut budget).unwrap().unwrap();
    assert_eq!(record.kind.0, 0x7777);
    assert_eq!(record.payload, b"xyz");
    assert_eq!(record.raw, bytes.get(4..).unwrap());
    assert!(record.procedure(&mut budget).unwrap().is_none());
    assert!(symbols.next_symbol(&mut budget).unwrap().is_none());
    let empty = direct(2, &[]);
    let section = CodeViewDebugSection::parse(&empty, FileOffset::new(0), &mut budget).unwrap();
    assert!(
        section
            .symbols(&mut budget)
            .unwrap()
            .unwrap()
            .next_symbol(&mut budget)
            .unwrap()
            .is_none()
    );
}

#[test]
fn every_incomplete_symbol_prefix_is_refused_without_cursor_advancement() {
    let ctx = context(ResourceBounds::default());
    let complete = symbol(SymKind(0x7777), b"xyz");
    for cut in 1..complete.len() {
        let bytes = direct(2, complete.get(..cut).unwrap());
        let mut budget = PassBudget::new(&ctx);
        let section =
            CodeViewDebugSection::parse(&bytes, FileOffset::new(100), &mut budget).unwrap();
        let mut symbols = section.symbols(&mut budget).unwrap().unwrap();
        for _ in 0..2 {
            match symbols.next_symbol(&mut budget).unwrap_err() {
                CodeViewReadError::SymbolHeader { offset, .. }
                | CodeViewReadError::SymbolPayload { offset, .. } => assert_eq!(offset.get(), 104),
                other => panic!("unexpected original symbol refusal: {other:?}"),
            }
        }
    }
}

#[test]
fn invalid_symbol_lengths_do_not_become_empty_success() {
    let ctx = context(ResourceBounds::default());
    for length in [0_u16, 1] {
        let mut raw = length.to_le_bytes().to_vec();
        raw.extend_from_slice(&0x7777_u16.to_le_bytes());
        let bytes = direct(2, &raw);
        let mut budget = PassBudget::new(&ctx);
        let section = CodeViewDebugSection::parse(&bytes, FileOffset::new(0), &mut budget).unwrap();
        assert!(
            matches!(section.symbols(&mut budget).unwrap().unwrap().next_symbol(&mut budget), Err(CodeViewReadError::SymbolLength { length: actual, .. }) if actual == length)
        );
    }
}

#[test]
fn incomplete_subsection_headers_payloads_and_padding_have_distinct_refusals() {
    let complete = c13(0x7777, b"abc");
    let ctx = context(ResourceBounds::default());
    for cut in 5..complete.len() {
        let mut budget = PassBudget::new(&ctx);
        let section = CodeViewDebugSection::parse(
            complete.get(..cut).unwrap(),
            FileOffset::new(100),
            &mut budget,
        )
        .unwrap();
        let mut subsections = section.subsections(&mut budget).unwrap().unwrap();
        for _ in 0..2 {
            let error = subsections.next_subsection(&mut budget).unwrap_err();
            match (cut, error) {
                (5..=11, CodeViewReadError::SubsectionHeader { offset, .. })
                | (12..=14, CodeViewReadError::SubsectionPayload { offset, .. })
                | (15, CodeViewReadError::SubsectionPadding { offset, .. }) => {
                    assert_eq!(offset.get(), 104);
                }
                (_, other) => panic!("unexpected original subsection refusal: {other:?}"),
            }
        }
    }
}

#[test]
fn native_name_refusal_keeps_the_complete_original_record() {
    let ctx = context(ResourceBounds::default());
    let full = procedure(SymKind::S_GPROC32, b"name", false);
    let payload = full.get(4..full.len() - 1).unwrap();
    let bytes = direct(2, &symbol(SymKind::S_GPROC32, payload));
    let mut budget = PassBudget::new(&ctx);
    let section = CodeViewDebugSection::parse(&bytes, FileOffset::new(0), &mut budget).unwrap();
    let record = section
        .symbols(&mut budget)
        .unwrap()
        .unwrap()
        .next_symbol(&mut budget)
        .unwrap()
        .unwrap();
    assert_eq!(record.payload, payload);
    assert!(
        matches!(record.procedure(&mut budget), Err(CodeViewReadError::ProcedureName { offset, kind, .. }) if offset.get() == 4 && kind == SymKind::S_GPROC32)
    );
}

#[test]
fn unqualified_procedure_layouts_keep_explicit_raw_kind() {
    let bytes = direct(2, &symbol(SymKind(0x0204), &[]));
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let section = CodeViewDebugSection::parse(&bytes, FileOffset::new(0), &mut budget).unwrap();
    let record = section
        .symbols(&mut budget)
        .unwrap()
        .unwrap()
        .next_symbol(&mut budget)
        .unwrap()
        .unwrap();
    assert!(
        matches!(record.procedure(&mut budget), Err(CodeViewReadError::UnsupportedProcedure { kind, .. }) if kind.0 == 0x0204)
    );
}

#[test]
fn original_signature_span_and_consumed_budgets_are_not_restarted() {
    let signature = 2_u32.to_le_bytes();
    let ctx = context(ResourceBounds::default());
    for cut in 0..signature.len() {
        assert!(matches!(
            CodeViewDebugSection::parse(
                signature.get(..cut).unwrap(),
                FileOffset::new(0),
                &mut PassBudget::new(&ctx)
            ),
            Err(CodeViewReadError::Signature { .. })
        ));
    }
    assert!(matches!(
        CodeViewDebugSection::parse(
            &signature,
            FileOffset::new(u64::MAX),
            &mut PassBudget::new(&ctx)
        ),
        Err(CodeViewReadError::SpanOverflow { .. })
    ));
    let unknown = 0xfeed_u32.to_le_bytes();
    assert!(matches!(
        CodeViewDebugSection::parse(&unknown, FileOffset::new(0), &mut PassBudget::new(&ctx)),
        Err(CodeViewReadError::UnsupportedSignature { signature: 0xfeed })
    ));
    let tight = context(ResourceBounds::builder().entry_count(1).build());
    let mut budget = PassBudget::new(&tight);
    let section = CodeViewDebugSection::parse(&signature, FileOffset::new(0), &mut budget).unwrap();
    assert!(matches!(
        section.symbols(&mut budget),
        Err(CodeViewReadError::Stopped(_))
    ));
    let expired = context(ResourceBounds::builder().pass_time_budget_ms(0).build());
    assert!(matches!(
        CodeViewDebugSection::parse(
            &signature,
            FileOffset::new(0),
            &mut PassBudget::new(&expired)
        ),
        Err(CodeViewReadError::Stopped(_))
    ));
}

#[test]
fn original_input_and_previously_charged_memory_refusals_are_preserved() {
    let signature = 2_u32.to_le_bytes();
    let small = context(ResourceBounds::builder().input_size_bytes(3).build());
    assert!(matches!(
        CodeViewDebugSection::parse(&signature, FileOffset::new(0), &mut PassBudget::new(&small)),
        Err(CodeViewReadError::Stopped(_))
    ));
    let admission =
        size_of::<CodeViewDebugSection<'_>>() + precision_pass_host::COLLECTION_OVERHEAD_BYTES;
    let memory = context(
        ResourceBounds::builder()
            .pass_memory_bytes(admission as u64)
            .build(),
    );
    assert!(
        CodeViewDebugSection::parse(
            &signature,
            FileOffset::new(0),
            &mut PassBudget::new(&memory)
        )
        .is_ok()
    );
    let failure = CodeViewDebugSection::parse(
        &signature,
        FileOffset::new(0),
        &mut PassBudget::new(&memory),
    )
    .unwrap_err();
    assert!(
        matches!(
            failure,
            CodeViewReadError::Stopped(precision_pass_host::PassStop::Bound(
                precision_resource_bounds::ResourceBoundError::LimitReached {
                    bound: precision_resource_bounds::ResourceBound::PassMemory,
                    limit,
                    attempted,
                }
            )) if limit == admission as u64 && attempted == (admission + size_of::<CodeViewDebugSection<'_>>()) as u64
        ),
        "{failure:?}"
    );
    let prepaid = context(
        ResourceBounds::builder()
            .pass_memory_bytes(admission as u64)
            .build(),
    );
    let mut consumed = PassBudget::new(&prepaid);
    consumed.charge_payload(admission).unwrap();
    assert!(matches!(
        CodeViewDebugSection::parse(&signature, FileOffset::new(0), &mut consumed),
        Err(CodeViewReadError::Stopped(_))
    ));
}

#[test]
fn incomplete_procedure_fields_are_distinct_from_native_name_refusals() {
    let bytes = direct(2, &symbol(SymKind::S_GPROC32, &[0; 8]));
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let section = CodeViewDebugSection::parse(&bytes, FileOffset::new(0), &mut budget).unwrap();
    let record = section
        .symbols(&mut budget)
        .unwrap()
        .unwrap()
        .next_symbol(&mut budget)
        .unwrap()
        .unwrap();
    assert_eq!(record.payload, &[0; 8]);
    assert!(
        matches!(record.procedure(&mut budget), Err(CodeViewReadError::ProcedureFields { kind, .. }) if kind == SymKind::S_GPROC32)
    );
}
