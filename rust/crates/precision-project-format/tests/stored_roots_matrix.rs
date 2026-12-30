//! The acceptance matrix of the stored-bytes source validation, one test per cell.
//!
//! Rows are the six stored roots; columns are the D1 features (defaults, skips, duplicates, unknown fields,
//! first-success untagged) and the D2 inputs (huge valid, corrupt, huge escaped, huge numeric, long array, deep
//! ignored, invalid discarded value, failed untagged candidate, malformed suffix after an earlier byte mismatch).
//! Every cell runs the same text through the real root type's serde path and through the source path.
#![cfg(test)]
#![forbid(unsafe_code)]

#[path = "stored_roots_matrix/lexical.rs"]
mod lexical;
#[path = "stored_roots_matrix/replay.rs"]
mod replay;
#[path = "support/source_parity.rs"]
mod source_parity;
#[path = "support/stored_roots.rs"]
mod stored_roots;

use precision_claims::{
    Claim, ClaimContent, NamespaceEvidence, NativeQualificationRefusal, SelectedAnalysisSet,
};
use precision_resource_bounds::RunAttestation;
use precision_types::IntegerValue;
use serde_json::Value;
use stored_roots::{
    Stage, Verdict, canonical, cell, claim, claim_content, fact_key, integer, namespace_evidence,
    run_attestation, selected_analysis_set,
};

const ACCEPTED: Verdict = Verdict::Accepted;
const MALFORMED: Verdict = Verdict::Refused(Stage::Malformed);
const MODEL: Verdict = Verdict::Refused(Stage::Model);
const NOT_CANONICAL: Verdict = Verdict::Refused(Stage::NotCanonical);

/// Discarded nesting far beyond serde's own recursion limit and any native stack the parser could spend.
const DEEP: usize = 10_000;

#[test]
fn rejected_element_alternatives_retain_both_original_account_owners() {
    use precision_claims::Element;
    use precision_project_format::{ModelSourceError, SourceDocument};
    use precision_resource_bounds::{ResourceBounds, ScopedMemory};
    use precision_wire_model::SourceModel;
    use std::{convert::Infallible, ops::ControlFlow};

    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"null", &memory).unwrap();
    let outcome = document
        .with_model::<Element, Infallible>(&mut |_| panic!("neither alternative accepts null"));
    let Err(ModelSourceError::Domain { mut source }) = outcome else {
        panic!("both original model refusals must survive")
    };
    let mut leases = [None, None];
    let mut count = 0;
    assert!(matches!(
        Element::visit_source_failure_diagnostics(&mut source, &mut |lease| {
            leases[count] = Some(lease);
            count += 1;
            Ok(ControlFlow::Continue(()))
        }),
        Ok(ControlFlow::Continue(()))
    ));
    assert_eq!(count, 2);
    let retained = memory.retained_bytes();
    assert!(retained > 0);
    drop(source);
    assert_eq!(memory.retained_bytes(), retained);
    drop(leases);
    assert_eq!(memory.retained_bytes(), 0);
}

fn evidence_text() -> Vec<u8> {
    canonical(&namespace_evidence(1))
}

fn content_text() -> Vec<u8> {
    canonical(&claim_content(vec![fact_key(0x2000)]))
}

fn claim_text() -> Vec<u8> {
    canonical(&claim(0x1000))
}

fn integer_text() -> Vec<u8> {
    canonical(&integer(&[0, 128]))
}

fn selection_text() -> Vec<u8> {
    canonical(&selected_analysis_set())
}

fn attestation_text() -> Vec<u8> {
    canonical(&run_attestation())
}

/// The text with `member` repeated as its first member, for a root whose text is an object opened by `opening`.
fn with_repeated_first_member(text: &[u8], opening: &str, member: &str, pointer: &str) -> Vec<u8> {
    let value: Value = serde_json::from_slice(text).unwrap();
    let at = value.pointer(pointer).unwrap();
    let repeated = serde_json::to_string(at.get(member).unwrap()).unwrap();
    let rest = std::str::from_utf8(text)
        .unwrap()
        .strip_prefix(opening)
        .unwrap();
    format!("{opening}\"{member}\":{repeated},{rest}").into_bytes()
}

/// The text with a member `zz` holding `payload` inserted first, after `opening`.
fn with_extra_first_member(text: &[u8], opening: &str, payload: &str) -> Vec<u8> {
    let rest = std::str::from_utf8(text)
        .unwrap()
        .strip_prefix(opening)
        .unwrap();
    format!("{opening}\"zz\":{payload},{rest}").into_bytes()
}

fn nested(depth: usize) -> String {
    format!("{}{}", "[".repeat(depth), "]".repeat(depth))
}

/// The text with its first byte replaced by a space: a valid alternate spelling that mismatches at once.
fn with_leading_space(text: &[u8]) -> Vec<u8> {
    [b" ".as_slice(), text].concat()
}

/// The text with malformed bytes after its end.
fn with_malformed_suffix(text: &[u8]) -> Vec<u8> {
    [text, b"x"].concat()
}

/// The text cut one byte short.
fn truncated(text: &[u8]) -> Vec<u8> {
    text.get(..text.len() - 1).unwrap().to_vec()
}

macro_rules! suffix_cells {
    ($root:ty, $text:expr, $mismatch:ident, $suffix:ident, $corrupt:ident) => {
        #[test]
        fn $mismatch() {
            cell::<$root>(&with_leading_space(&$text), ACCEPTED);
        }

        #[test]
        fn $suffix() {
            cell::<$root>(
                &with_malformed_suffix(&with_leading_space(&$text)),
                MALFORMED,
            );
        }

        #[test]
        fn $corrupt() {
            cell::<$root>(&truncated(&$text), MALFORMED);
        }
    };
}

// Malformed suffix after an earlier byte mismatch, and corrupt input, for every root (D2, R9.2).
suffix_cells!(
    NamespaceEvidence,
    evidence_text(),
    evidence_alternate_spelling_projects_the_same_value,
    evidence_malformed_suffix_after_a_mismatch_is_malformed,
    evidence_truncated_is_malformed
);
suffix_cells!(
    ClaimContent,
    content_text(),
    content_alternate_spelling_projects_the_same_value,
    content_malformed_suffix_after_a_mismatch_is_malformed,
    content_truncated_is_malformed
);
suffix_cells!(
    Claim,
    claim_text(),
    claim_alternate_spelling_projects_the_same_value,
    claim_malformed_suffix_after_a_mismatch_is_malformed,
    claim_truncated_is_malformed
);
suffix_cells!(
    IntegerValue,
    integer_text(),
    integer_alternate_spelling_projects_the_same_value,
    integer_malformed_suffix_after_a_mismatch_is_malformed,
    integer_truncated_is_malformed
);
suffix_cells!(
    SelectedAnalysisSet,
    selection_text(),
    selection_alternate_spelling_projects_the_same_value,
    selection_malformed_suffix_after_a_mismatch_is_malformed,
    selection_truncated_is_malformed
);
suffix_cells!(
    RunAttestation,
    attestation_text(),
    attestation_alternate_spelling_projects_the_same_value,
    attestation_malformed_suffix_after_a_mismatch_is_malformed,
    attestation_truncated_is_malformed
);

// The samples themselves agree with the owned codecs: the accepted cell every other cell varies.
#[test]
fn every_sample_is_accepted_in_both_modes() {
    cell::<NamespaceEvidence>(&evidence_text(), ACCEPTED);
    cell::<ClaimContent>(&content_text(), ACCEPTED);
    cell::<Claim>(&claim_text(), ACCEPTED);
    cell::<IntegerValue>(&integer_text(), ACCEPTED);
    cell::<SelectedAnalysisSet>(&selection_text(), ACCEPTED);
    cell::<RunAttestation>(&attestation_text(), ACCEPTED);
}

// D1 duplicates: a repeated member is refused as serde refuses it.
#[test]
fn evidence_duplicate_member_is_refused() {
    let text = with_repeated_first_member(&evidence_text(), "{", "namespace", "");
    cell::<NamespaceEvidence>(&text, MODEL);
}

#[test]
fn content_duplicate_member_is_refused() {
    let text = with_repeated_first_member(&content_text(), "{", "element", "");
    cell::<ClaimContent>(&text, MODEL);
}

#[test]
fn claim_duplicate_member_is_refused() {
    let text = with_repeated_first_member(&claim_text(), "{", "id", "");
    cell::<Claim>(&text, MODEL);
}

#[test]
fn selection_duplicate_member_is_refused() {
    let text = with_repeated_first_member(&selection_text(), "[{", "namespace", "/0");
    cell::<SelectedAnalysisSet>(&text, MODEL);
}

// D1 unknown fields: refused where the declaration denies them.
#[test]
fn evidence_unknown_member_is_refused() {
    let text = with_extra_first_member(&evidence_text(), "{", "1");
    cell::<NamespaceEvidence>(&text, MODEL);
}

#[test]
fn content_unknown_member_is_refused() {
    let text = with_extra_first_member(&content_text(), "{", "1");
    cell::<ClaimContent>(&text, MODEL);
}

#[test]
fn claim_unknown_member_is_refused() {
    let text = with_extra_first_member(&claim_text(), "{", "1");
    cell::<Claim>(&text, MODEL);
}

#[test]
fn selection_unknown_member_is_refused() {
    let text = with_extra_first_member(&selection_text(), "[{", "1");
    cell::<SelectedAnalysisSet>(&text, MODEL);
}

// D2 deep ignored: deep content inside an unknown member is refused as serde refuses the unknown member.
#[test]
fn evidence_deep_unknown_member_is_refused() {
    let text = with_extra_first_member(&evidence_text(), "{", &nested(DEEP));
    cell::<NamespaceEvidence>(&text, MODEL);
}

#[test]
fn content_deep_unknown_member_is_refused() {
    let text = with_extra_first_member(&content_text(), "{", &nested(DEEP));
    cell::<ClaimContent>(&text, MODEL);
}

#[test]
fn claim_deep_unknown_member_is_refused() {
    let text = with_extra_first_member(&claim_text(), "{", &nested(DEEP));
    cell::<Claim>(&text, MODEL);
}

// D1 defaults and skips: an omitted default and the same default spelled out project the same value.
#[test]
fn content_defaults_spelled_out_agree_with_their_omission() {
    let mut value: Value = serde_json::from_slice(&content_text()).unwrap();
    let object = value.as_object_mut().unwrap();
    object.insert("anchor".to_owned(), Value::Null);
    object.insert("detail".to_owned(), Value::Null);
    object.insert("decision".to_owned(), Value::Null);
    let text = serde_json::to_vec(&value).unwrap();
    cell::<ClaimContent>(&text, ACCEPTED);
}

#[test]
fn content_without_its_optional_dependencies_member_is_the_default() {
    let mut value: Value = serde_json::from_slice(&content_text()).unwrap();
    value.as_object_mut().unwrap().remove("dependencies");
    let text = serde_json::to_vec(&value).unwrap();
    cell::<ClaimContent>(&text, ACCEPTED);
    let mut explicit: Value = serde_json::from_slice(&text).unwrap();
    explicit
        .as_object_mut()
        .unwrap()
        .insert("dependencies".to_owned(), Value::Array(Vec::new()));
    cell::<ClaimContent>(&serde_json::to_vec(&explicit).unwrap(), ACCEPTED);
}

#[test]
fn claim_defaults_spelled_out_agree_with_their_omission() {
    let mut value: Value = serde_json::from_slice(&claim_text()).unwrap();
    let content = value.get_mut("content").unwrap().as_object_mut().unwrap();
    content.insert("anchor".to_owned(), Value::Null);
    content.insert("dependencies".to_owned(), Value::Array(Vec::new()));
    let text = serde_json::to_vec(&value).unwrap();
    cell::<Claim>(&text, ACCEPTED);
}

#[test]
fn evidence_fact_component_default_spelled_out_agrees_with_its_omission() {
    let mut value: Value = serde_json::from_slice(&evidence_text()).unwrap();
    let fact = &mut value["reads"][0]["selector"]["fact"];
    fact.as_object_mut()
        .unwrap()
        .insert("component".to_owned(), Value::Null);
    let text = serde_json::to_vec(&value).unwrap();
    cell::<NamespaceEvidence>(&text, ACCEPTED);
}

#[test]
fn selection_attribution_default_spelled_out_agrees_with_its_omission() {
    let mut value: Value = serde_json::from_slice(&selection_text()).unwrap();
    value[0]["selected_by"]
        .as_object_mut()
        .unwrap()
        .insert("llm".to_owned(), Value::Null);
    let text = serde_json::to_vec(&value).unwrap();
    cell::<SelectedAnalysisSet>(&text, ACCEPTED);
}

// D2 failed untagged candidate (R9.3): the element's first spelling fails and the second is tried.
#[test]
fn content_element_of_the_second_untagged_spelling_is_accepted() {
    let mut value: Value = serde_json::from_slice(&content_text()).unwrap();
    value["element"] = serde_json::json!({ "type_id": "0".repeat(64) });
    let text = serde_json::to_vec(&value).unwrap();
    cell::<ClaimContent>(&text, ACCEPTED);
}

#[test]
fn content_element_matching_no_untagged_spelling_is_refused() {
    let mut value: Value = serde_json::from_slice(&content_text()).unwrap();
    value["element"] = serde_json::json!({ "input": "zz", "type_id": "00" });
    let text = serde_json::to_vec(&value).unwrap();
    cell::<ClaimContent>(&text, MODEL);
}

#[test]
fn claim_element_of_the_second_untagged_spelling_keeps_the_identifier_check() {
    let mut value: Value = serde_json::from_slice(&claim_text()).unwrap();
    value["content"]["element"] = serde_json::json!({ "type_id": "0".repeat(64) });
    let text = serde_json::to_vec(&value).unwrap();
    // The stored identifier no longer derives from the content, which is refused after the element is accepted.
    cell::<Claim>(&text, MODEL);
}

#[test]
fn evidence_fact_element_matching_no_untagged_spelling_is_refused() {
    let mut value: Value = serde_json::from_slice(&evidence_text()).unwrap();
    value["reads"][0]["selector"]["fact"]["element"] = serde_json::json!({ "input": 1 });
    let text = serde_json::to_vec(&value).unwrap();
    cell::<NamespaceEvidence>(&text, MODEL);
}

// D2 invalid discarded value: a refused text whose invalid part is an ignored duplicate is still refused.
#[test]
fn attestation_invalid_discarded_value_is_refused() {
    let text = br#"{"pass-memory":"x","pass-memory":"2"}"#;
    cell::<RunAttestation>(text, MODEL);
}

#[test]
fn attestation_noncanonical_discarded_decimal_is_not_canonical() {
    let text = br#"{"pass-memory":"000","pass-memory":"2"}"#;
    cell::<RunAttestation>(text, NOT_CANONICAL);
}

// D2 huge numeric: a number far above the scratch allowance is refused by its target type, not accepted.
#[test]
fn evidence_huge_numeric_return_read_is_refused() {
    let mut value: Value = serde_json::from_slice(&evidence_text()).unwrap();
    let digits = "9".repeat(40_000);
    value["qualification"]["return_reads"][0] = Value::String(digits);
    let text = serde_json::to_vec(&value).unwrap();
    cell::<NamespaceEvidence>(&text, MODEL);
}

#[test]
fn selection_huge_numeric_minimum_is_refused() {
    let digits = "9".repeat(40_000);
    let text = String::from_utf8(selection_text()).unwrap().replace(
        "\"minimum_string_characters\":4",
        &format!("\"minimum_string_characters\":{digits}"),
    );
    cell::<SelectedAnalysisSet>(text.as_bytes(), MODEL);
}

// D2 huge escaped: a long escaped string where a name is read.
#[test]
fn content_huge_escaped_name_is_refused_as_serde_refuses_it() {
    let escaped = r"a".repeat(20_000);
    let text = String::from_utf8(content_text())
        .unwrap()
        .replace("\"main\"", &format!("\"{escaped}\""));
    cell::<ClaimContent>(text.as_bytes(), MODEL);
}

#[test]
fn claim_huge_escaped_name_is_refused_as_serde_refuses_it() {
    let escaped = r"a".repeat(20_000);
    let text = String::from_utf8(claim_text())
        .unwrap()
        .replace("\"main\"", &format!("\"{escaped}\""));
    cell::<Claim>(text.as_bytes(), MODEL);
}

#[test]
fn evidence_huge_escaped_witness_is_refused() {
    let escaped = r"0".repeat(20_000);
    let mut value: Value = serde_json::from_slice(&evidence_text()).unwrap();
    value["reads"][1]["witness"] = Value::String("x".to_owned());
    let text = serde_json::to_string(&value)
        .unwrap()
        .replace("\"x\"", &format!("\"{escaped}\""));
    cell::<NamespaceEvidence>(text.as_bytes(), MODEL);
}

#[test]
fn selection_huge_escaped_producer_name_is_refused() {
    let escaped = r"a".repeat(20_000);
    let text = String::from_utf8(selection_text())
        .unwrap()
        .replace("\"set-parity-fixture\"", &format!("\"{escaped}\""));
    cell::<SelectedAnalysisSet>(text.as_bytes(), MODEL);
}

// D2 long array: a sequence far above the scratch allowance of one record.
#[test]
fn content_long_dependency_array_is_refused_by_the_entry_budget_or_accepted_in_order() {
    let dependencies = (0..2_000u64)
        .map(|index| fact_key(0x4000 + index))
        .collect();
    let owned = claim_content(dependencies);
    cell::<ClaimContent>(&canonical(&owned), ACCEPTED);
}

#[test]
fn selection_long_entry_array_is_accepted() {
    let mut value: Value = serde_json::from_slice(&selection_text()).unwrap();
    let entries: Vec<Value> = (0..3_000u64)
        .map(|index| Value::String(index.to_string()))
        .collect();
    value[0]["request"]["additional_entries"] = Value::Array(entries);
    let text = serde_json::to_vec(&value).unwrap();
    cell::<SelectedAnalysisSet>(&text, ACCEPTED);
}

// The qualification refusal variants keep their causes through the source (kept from the earlier fixtures).
#[test]
fn evidence_with_every_refusal_of_one_address_is_accepted() {
    let mut owned = namespace_evidence(1);
    owned.qualification.refusals = vec![NativeQualificationRefusal::UnprovenRoot {
        address: precision_binary_model::VirtualAddress::new(2),
    }];
    cell::<NamespaceEvidence>(&canonical(&owned), ACCEPTED);
}

// The harness can fail: a verdict the real root type contradicts is a failed cell, not a passed one.
#[test]
#[should_panic(expected = "the source verdict")]
fn a_cell_expecting_the_wrong_verdict_fails() {
    cell::<ClaimContent>(&content_text(), MODEL);
}

#[test]
#[should_panic(expected = "the source verdict")]
fn a_cell_expecting_acceptance_of_a_refused_text_fails() {
    cell::<ClaimContent>(
        &with_extra_first_member(&content_text(), "{", "1"),
        ACCEPTED,
    );
}

#[test]
#[should_panic(expected = "the source verdict")]
fn a_cell_expecting_malformed_for_a_model_refusal_fails() {
    cell::<ClaimContent>(
        &with_extra_first_member(&content_text(), "{", "1"),
        MALFORMED,
    );
}

// D2 failed untagged candidate (R9.3): the decision's examined entries are inline or referenced, each tried in order.
fn decision_text() -> Vec<u8> {
    canonical(&stored_roots::content_with_analysis(
        stored_roots::ordered_inline_entries(),
    ))
}

#[test]
fn content_decision_with_inline_entries_is_accepted() {
    cell::<ClaimContent>(&decision_text(), ACCEPTED);
}

#[test]
fn content_decision_with_a_referenced_entry_is_accepted() {
    let mut entries = vec![
        stored_roots::referenced_entry(b"alpha", b"store"),
        stored_roots::inline_entry(b"beta", b"store"),
    ];
    entries.sort_by_key(precision_claims::ExaminedNamespaceEntry::namespace);
    cell::<ClaimContent>(
        &canonical(&stored_roots::content_with_analysis(entries)),
        ACCEPTED,
    );
}

#[test]
fn content_decision_entry_matching_neither_untagged_spelling_is_refused() {
    let mut value: Value = serde_json::from_slice(&decision_text()).unwrap();
    value["decision"]["analysis"]["namespaces"][0] = serde_json::json!({ "namespace": 1 });
    cell::<ClaimContent>(&serde_json::to_vec(&value).unwrap(), MODEL);
}

#[test]
fn claim_decision_entry_matching_neither_untagged_spelling_is_refused() {
    let claim = precision_claims::Claim::new(stored_roots::content_with_analysis(
        stored_roots::ordered_inline_entries(),
    ));
    let mut value: Value = serde_json::from_slice(&canonical(&claim)).unwrap();
    value["content"]["decision"]["analysis"]["namespaces"][1] = serde_json::json!(["unexpected"]);
    cell::<Claim>(&serde_json::to_vec(&value).unwrap(), MODEL);
}

#[test]
fn evidence_fact_element_of_the_second_untagged_spelling_is_accepted() {
    let mut value: Value = serde_json::from_slice(&evidence_text()).unwrap();
    value["reads"][0]["selector"]["fact"]["element"] =
        serde_json::json!({ "type_id": "0".repeat(64) });
    cell::<NamespaceEvidence>(&serde_json::to_vec(&value).unwrap(), ACCEPTED);
}

// D2 huge valid: a text larger than the pass-memory allowance either streams or is refused at admission, with a peak
// inside the allowance; the same text projects once the allowance has room for the source index.
const ADMISSION: Verdict = Verdict::Refused(Stage::Admission);

fn huge_cell<Root>(text: &[u8], streams: bool)
where
    Root: precision_wire_model::SourceModel
        + serde::de::DeserializeOwned
        + serde::Serialize
        + precision_wire_model::WireValue,
{
    let tight = u64::try_from(text.len() / 4).unwrap();
    let (verdict, peak) = stored_roots::bounded_verdict::<Root>(text, tight);
    let expected = if streams { ACCEPTED } else { ADMISSION };
    assert_eq!(verdict, expected, "a text four times the allowance");
    assert!(peak <= tight, "requested layout peak {peak} over {tight}");
    eprintln!(
        "root={} source_bytes={} allowance_bytes={tight} heap_peak_bytes={peak}",
        std::any::type_name::<Root>(),
        text.len()
    );
    let room = u64::try_from(text.len()).unwrap() * 8;
    let (verdict, peak) = stored_roots::bounded_verdict::<Root>(text, room);
    assert_eq!(verdict, ACCEPTED, "a text with room");
    assert!(peak <= room, "requested layout peak {peak} over {room}");
    cell::<Root>(text, ACCEPTED);
}

#[test]
fn evidence_huge_valid_is_bounded_by_the_allowance() {
    huge_cell::<NamespaceEvidence>(&canonical(&namespace_evidence(4_096)), false);
}

#[test]
fn content_huge_valid_is_bounded_by_the_allowance() {
    let dependencies = (0..2_000u64)
        .map(|index| fact_key(0x4000 + index))
        .collect();
    huge_cell::<ClaimContent>(&canonical(&claim_content(dependencies)), true);
}

#[test]
fn claim_huge_valid_is_bounded_by_the_allowance() {
    let dependencies = (0..2_000u64)
        .map(|index| fact_key(0x4000 + index))
        .collect();
    let claim = precision_claims::Claim::new(claim_content(dependencies));
    huge_cell::<Claim>(&canonical(&claim), true);
}

#[test]
fn selection_huge_valid_is_bounded_by_the_allowance() {
    let mut value: Value = serde_json::from_slice(&selection_text()).unwrap();
    for entry_count in [3_000u64, 6_000] {
        let entries: Vec<Value> = (0..entry_count)
            .map(|index| Value::String(index.to_string()))
            .collect();
        value[0]["request"]["additional_entries"] = Value::Array(entries);
        let bytes = serde_json::to_vec(&value).unwrap();
        if entry_count == 3_000 {
            cell::<SelectedAnalysisSet>(&bytes, ACCEPTED);
        } else {
            huge_cell::<SelectedAnalysisSet>(&bytes, true);
        }
    }
}

// MF-2: SpanRecord does not deny unknown members and is reachable from the evidence through a decode refusal, so an
// unknown member inside it is an accept cell, asserted equal to serde's acceptance.
#[test]
fn evidence_unknown_member_inside_a_span_record_is_accepted_as_serde_accepts_it() {
    use precision_binary_model::{
        ByteCount, DecodeError, InstructionByteSpan, InstructionEncodingError,
    };
    let span = |offset: u64, length: u64| {
        InstructionByteSpan::builder()
            .offset(ByteCount::new(offset))
            .length(ByteCount::new(length))
            .build()
            .unwrap()
    };
    let mut owned = namespace_evidence(1);
    owned.qualification.refusals = vec![NativeQualificationRefusal::Decode {
        address: precision_binary_model::VirtualAddress::new(3),
        source: DecodeError::Encoding(InstructionEncodingError::Overlap {
            first: span(0, 2),
            second: span(1, 2),
        }),
    }];
    cell::<NamespaceEvidence>(&canonical(&owned), ACCEPTED);
    let text = String::from_utf8(canonical(&owned)).unwrap();
    let spelled = text.replacen("\"offset\":", "\"zz\":1,\"offset\":", 1);
    assert_ne!(spelled, text, "the fixture reaches a span record");
    cell::<NamespaceEvidence>(spelled.as_bytes(), ACCEPTED);
}

// D2 invalid discarded value and deep content inside a discarded duplicate member or a failed untagged candidate:
// the content is validated, never skipped because the emitted output would omit it.
#[test]
fn content_invalid_value_of_a_discarded_duplicate_member_is_refused() {
    let text = String::from_utf8(content_text()).unwrap();
    let discarded = format!("{{\"source\":\"not a source\",{}", &text[1..]);
    cell::<ClaimContent>(discarded.as_bytes(), MODEL);
}

#[test]
fn content_deep_content_of_a_discarded_duplicate_member_is_refused() {
    let text = String::from_utf8(content_text()).unwrap();
    let discarded = format!("{{\"source\":{},{}", nested(DEEP), &text[1..]);
    cell::<ClaimContent>(discarded.as_bytes(), MODEL);
}

#[test]
fn claim_deep_content_of_a_discarded_duplicate_member_is_refused() {
    let text = String::from_utf8(claim_text()).unwrap();
    let discarded = format!("{{\"status\":{},{}", nested(DEEP), &text[1..]);
    cell::<Claim>(discarded.as_bytes(), MODEL);
}

#[test]
fn evidence_invalid_value_of_a_discarded_duplicate_member_is_refused() {
    let text = String::from_utf8(evidence_text()).unwrap();
    let discarded = format!("{{\"namespace\":\"not hex\",{}", &text[1..]);
    cell::<NamespaceEvidence>(discarded.as_bytes(), MODEL);
}

#[test]
fn content_deep_content_inside_a_failed_untagged_candidate_is_refused() {
    let mut value: Value = serde_json::from_slice(&content_text()).unwrap();
    value["element"] = Value::Null;
    let text = serde_json::to_string(&value).unwrap().replace(
        "\"element\":null",
        &format!("\"element\":{{\"input\":{}}}", nested(DEEP)),
    );
    cell::<ClaimContent>(text.as_bytes(), MODEL);
}

#[test]
fn claim_deep_content_inside_a_failed_untagged_candidate_is_refused() {
    let mut value: Value = serde_json::from_slice(&claim_text()).unwrap();
    value["content"]["element"] = Value::Null;
    let text = serde_json::to_string(&value).unwrap().replace(
        "\"element\":null",
        &format!("\"element\":{{\"input\":{}}}", nested(DEEP)),
    );
    cell::<Claim>(text.as_bytes(), MODEL);
}

#[test]
fn evidence_deep_content_inside_a_failed_untagged_candidate_is_refused() {
    let mut value: Value = serde_json::from_slice(&evidence_text()).unwrap();
    value["reads"][0]["selector"]["fact"]["element"] = Value::Null;
    let text = serde_json::to_string(&value).unwrap().replace(
        "\"element\":null",
        &format!("\"element\":{{\"input\":{}}}", nested(DEEP)),
    );
    cell::<NamespaceEvidence>(text.as_bytes(), MODEL);
}

// Integer and attestation cells that remain: a number outside a byte, deep content in an element, deep content in a
// discarded member value.
#[test]
fn integer_element_outside_a_byte_is_refused() {
    cell::<IntegerValue>(b"[0,256]", MODEL);
}

#[test]
fn integer_deeply_nested_element_is_refused_without_native_stack_growth() {
    let text = format!("[{}]", nested(DEEP));
    cell::<IntegerValue>(text.as_bytes(), MODEL);
}

#[test]
fn attestation_deeply_nested_value_of_a_discarded_member_is_refused() {
    let text = format!("{{\"pass-memory\":{},\"pass-memory\":\"2\"}}", nested(DEEP));
    cell::<RunAttestation>(text.as_bytes(), MODEL);
}

#[test]
fn attestation_deeply_nested_value_of_an_unknown_member_is_refused() {
    let text = format!("{{\"no-such-bound\":{}}}", nested(DEEP));
    cell::<RunAttestation>(text.as_bytes(), MODEL);
}

#[test]
fn selection_deep_content_inside_a_discarded_duplicate_member_is_refused() {
    let text = String::from_utf8(selection_text()).unwrap();
    let discarded = format!("[{{\"request\":{},{}", nested(DEEP), &text[2..]);
    cell::<SelectedAnalysisSet>(discarded.as_bytes(), MODEL);
}

#[test]
fn integer_huge_valid_streams_with_a_peak_independent_of_its_length() {
    for length in [1_000usize, 100_000] {
        let text = serde_json::to_vec(&vec![127_u8; length]).unwrap();
        let (verdict, peak) = stored_roots::bounded_verdict::<IntegerValue>(&text, 4096);
        assert_eq!(verdict, ACCEPTED);
        assert!(peak <= 4096, "{length} bytes peaked at {peak}");
    }
}

// W5a: the production entry names each stage by its own variant, and keeps the spelling comparison last.
#[test]
fn the_production_entry_reports_each_stage_by_its_own_variant() {
    use precision_project_format::{EmissionMode, StoredRootError, validate_stored_root};
    use precision_resource_bounds::ResourceBounds;
    use precision_resource_bounds::ScopedMemory;
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let check = |text: &[u8]| {
        validate_stored_root::<RunAttestation, _>(text, EmissionMode::Record, &memory)
    };
    let canonical_text = attestation_text();
    assert!(matches!(
        check(&canonical_text),
        Ok(std::ops::ControlFlow::Continue(()))
    ));
    assert!(matches!(
        check(br#"{"pass-memory":"1""#),
        Err(StoredRootError::Source { .. })
    ));
    assert!(matches!(
        check(br#"{"no-such-bound":"1"}"#),
        Err(StoredRootError::Model { .. })
    ));
    assert!(matches!(
        check(&with_leading_space(&canonical_text)),
        Err(StoredRootError::NotCanonical)
    ));
    assert!(matches!(
        check(&[canonical_text.as_slice(), b" "].concat()),
        Err(StoredRootError::NotCanonical)
    ));
    assert!(matches!(
        check(&[with_leading_space(&canonical_text).as_slice(), b"x"].concat()),
        Err(StoredRootError::Source { .. })
    ));
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn stored_root_keeps_model_replay_protocol_failure_distinct_from_document_validation() {
    use precision_project_format::{
        EmissionMode, SourceError, StoredRootError, validate_stored_root,
        validate_stored_root_checked,
    };
    use precision_resource_bounds::{ResourceBounds, ScopedMemory};
    use precision_wire_model::{
        ModelOperation, ModelVisitor, Projection, ProjectionError, SourceModel, SourceNode,
    };

    thread_local! { static CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
    struct MissingDelivery;
    impl SourceModel for MissingDelivery {
        type Error = std::convert::Infallible;
        fn visit_source_failure_diagnostics(
            source: &mut Self::Error,
            _: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
        ) -> Result<
            std::ops::ControlFlow<()>,
            precision_wire_model::SourceDiagnosticFinalizationError,
        > {
            match *source {}
        }
        fn with_source(
            _: &ModelOperation<'_, '_, '_, Self::Error>,
            _: SourceNode<'_>,
            _: &mut ModelVisitor<'_>,
        ) -> Result<Projection, Self::Error> {
            CALLS.with(|calls| calls.set(calls.get() + 1));
            Ok(Projection::Completed)
        }
    }

    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(1).unwrap();
    CALLS.with(|calls| calls.set(0));
    let unchecked =
        validate_stored_root::<MissingDelivery, _>(b"null", EmissionMode::Record, &memory);
    assert!(matches!(
        unchecked,
        Err(StoredRootError::ReplaySource {
            source: SourceError::Projection {
                source: ProjectionError::ZeroRoot
            }
        })
    ));
    CALLS.with(|calls| assert_eq!(calls.get(), 1));
    let checked = validate_stored_root_checked::<MissingDelivery, _, std::convert::Infallible>(
        b"null",
        EmissionMode::Record,
        &memory,
        &|| Ok(()),
    );
    assert!(matches!(
        checked,
        Err(StoredRootError::ReplaySource {
            source: SourceError::Projection {
                source: ProjectionError::ZeroRoot
            }
        })
    ));
    CALLS.with(|calls| assert_eq!(calls.get(), 2));
    assert_eq!(memory.retained_bytes(), 1);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}
