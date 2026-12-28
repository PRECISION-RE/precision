//! Sequential original scope relations, retained failures and cumulative admission.

use ms_codeview::syms::SymKind;
use precision_binary_model::FileOffset;
use precision_codeview::{
    CodeViewDebugSection, CodeViewScopeIndex, CodeViewScopeReadError, CodeViewSymbol,
};
use precision_pass_host::{PassBudget, PassContext};
use precision_resource_bounds::ResourceBounds;

fn context(bounds: ResourceBounds) -> PassContext {
    precision_fixtures::checked_pass_context(&bounds, CodeViewDebugSection::resource_declarations())
}

fn records<'data>(
    bytes: &'data [u8],
    budget: &mut PassBudget<'_>,
) -> Result<Vec<CodeViewSymbol<'data>>, Box<dyn std::error::Error>> {
    let section = CodeViewDebugSection::parse(bytes, FileOffset::new(0), budget)?;
    let mut cursor = section.symbols(budget)?.ok_or("missing direct stream")?;
    let mut records = Vec::new();
    while let Some(record) = cursor.next_symbol(budget)? {
        records.push(record);
    }
    Ok(records)
}

fn stream(kinds: &[SymKind]) -> Vec<u8> {
    let mut bytes = 2_u32.to_le_bytes().to_vec();
    for kind in kinds {
        bytes.extend_from_slice(&2_u16.to_le_bytes());
        bytes.extend_from_slice(&kind.0.to_le_bytes());
    }
    bytes
}

#[test]
fn nested_and_historical_scopes_keep_exact_parent_and_end_records()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = stream(&[
        SymKind::S_GPROC32,
        SymKind::S_WITH32,
        SymKind(0x0107),
        SymKind::S_END,
        SymKind::S_END,
        SymKind::S_END,
    ]);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let records = records(&bytes, &mut budget)?;
    let index = CodeViewScopeIndex::parse(&records, &mut budget)?;
    assert_eq!(index.scopes().count(), 3);
    assert!(index.diagnostics().is_empty());
    let outer = index
        .scope(FileOffset::new(4))
        .ok_or("missing outer")?
        .sequential_scope
        .as_ref()
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(outer.end.offset.get(), 24);
    assert!(outer.parent.is_none());
    let inner = index
        .scope(FileOffset::new(12))
        .ok_or("missing nested")?
        .sequential_scope
        .as_ref()
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(inner.end.offset.get(), 16);
    assert_eq!(inner.parent.ok_or("missing parent")?.offset.get(), 8);
    assert_eq!(inner.begin.raw, &bytes[12..16]);
    assert_eq!(inner.end.raw, &bytes[16..20]);
    Ok(())
}

#[test]
fn id_and_inline_end_kinds_close_their_original_scopes() -> Result<(), Box<dyn std::error::Error>> {
    let bytes = stream(&[
        SymKind::S_LPROC32_ID,
        SymKind::S_INLINESITE2,
        SymKind::S_INLINESITE_END,
        SymKind::S_PROC_ID_END,
    ]);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let records = records(&bytes, &mut budget)?;
    let index = CodeViewScopeIndex::parse(&records, &mut budget)?;
    assert!(index.scopes().all(|scope| scope.sequential_scope.is_ok()));
    assert_eq!(index.scopes().count(), 2);
    assert!(index.diagnostics().is_empty());
    Ok(())
}

#[test]
fn mismatched_unclosed_and_unmatched_records_do_not_hide_other_scopes()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = stream(&[
        SymKind::S_GPROC32,
        SymKind::S_INLINESITE_END,
        SymKind::S_GPROC32_ST,
        SymKind::S_END,
        SymKind::S_END,
        SymKind::S_LPROC32,
    ]);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let records = records(&bytes, &mut budget)?;
    let index = CodeViewScopeIndex::parse(&records, &mut budget)?;
    assert!(matches!(
        index
            .scope(FileOffset::new(4))
            .ok_or("missing mismatch")?
            .sequential_scope,
        Err(CodeViewScopeReadError::EndKind { .. })
    ));
    assert!(
        index
            .scope(FileOffset::new(12))
            .ok_or("missing valid scope")?
            .sequential_scope
            .is_ok()
    );
    assert!(matches!(
        index
            .scope(FileOffset::new(24))
            .ok_or("missing unclosed")?
            .sequential_scope,
        Err(CodeViewScopeReadError::Unclosed { .. })
    ));
    assert!(
        matches!(index.diagnostics(), [CodeViewScopeReadError::UnexpectedEnd { offset, .. }] if offset.get() == 20)
    );
    Ok(())
}

#[test]
fn repeated_positions_are_refused_instead_of_overwriting_scope_evidence()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = stream(&[SymKind::S_GPROC32, SymKind::S_END]);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let mut records = records(&bytes, &mut budget)?;
    let position = records.first().ok_or("missing first")?.offset;
    records.get_mut(1).ok_or("missing second")?.offset = position;
    assert!(matches!(
        CodeViewScopeIndex::parse(&records, &mut budget),
        Err(CodeViewScopeReadError::RecordOrder { .. })
    ));
    Ok(())
}

#[test]
fn original_scope_admission_and_complete_empty_streams_remain_distinct()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = stream(&[SymKind::S_GPROC32, SymKind::S_END]);
    let ctx = context(ResourceBounds::builder().entry_count(5).build());
    let mut budget = PassBudget::new(&ctx);
    let records = records(&bytes, &mut budget)?;
    assert!(matches!(
        CodeViewScopeIndex::parse(&records, &mut budget),
        Err(CodeViewScopeReadError::Stopped(_))
    ));
    let fresh = context(ResourceBounds::default());
    let mut empty_budget = PassBudget::new(&fresh);
    let empty = CodeViewScopeIndex::parse(&[], &mut empty_budget)?;
    assert_eq!(empty.scopes().count(), 0);
    assert!(empty.diagnostics().is_empty());
    let spent = context(ResourceBounds::builder().pass_time_budget_ms(0).build());
    assert!(matches!(
        CodeViewScopeIndex::parse(&[], &mut PassBudget::new(&spent)),
        Err(CodeViewScopeReadError::Stopped(_))
    ));
    Ok(())
}

#[test]
fn unqualified_named_procedures_are_not_successful_absence_or_lost_scope_openers()
-> Result<(), Box<dyn std::error::Error>> {
    for kind in [
        SymKind::S_GMANPROC,
        SymKind::S_LMANPROC,
        SymKind::S_LPROCIA64,
        SymKind::S_GPROCIA64_ID,
        SymKind::S_LPROCMIPS_ID,
        SymKind(0x1114),
        SymKind(0x1010),
        SymKind(0x101a),
        SymKind(0x0204),
    ] {
        let end = if [SymKind::S_GPROCIA64_ID, SymKind::S_LPROCMIPS_ID].contains(&kind) {
            SymKind::S_PROC_ID_END
        } else {
            SymKind::S_END
        };
        let bytes = stream(&[kind, end]);
        let ctx = context(ResourceBounds::default());
        let mut budget = PassBudget::new(&ctx);
        let records = records(&bytes, &mut budget)?;
        assert!(
            matches!(records.first().ok_or("missing procedure")?.procedure(&mut budget),
            Err(precision_codeview::CodeViewReadError::UnsupportedProcedure { kind: actual, .. }) if actual == kind)
        );
        let index = CodeViewScopeIndex::parse(&records, &mut budget)?;
        assert_eq!(index.scopes().count(), 1);
        assert!(index.scopes().all(|scope| scope.sequential_scope.is_ok()));
        assert!(index.diagnostics().is_empty());
    }
    Ok(())
}
