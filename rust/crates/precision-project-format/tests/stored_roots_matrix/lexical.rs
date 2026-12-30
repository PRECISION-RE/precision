use std::convert::Infallible;
use std::error::Error as _;

use justjson::ErrorKind;
use precision_claims::{Claim, ClaimContent, NamespaceEvidence, SelectedAnalysisSet};
use precision_project_format::{
    SourceError, StoredRootError, validate_stored_root, validate_stored_root_checked,
};
use precision_resource_bounds::{ResourceBounds, RunAttestation, ScopedMemory};
use precision_types::IntegerValue;
use precision_wire_model::SourceModel;
use serde_json::Value;

use super::{
    claim_text, content_text, evidence_text, selection_text, stored_roots::MODES,
    with_extra_first_member,
};

const MARKER: &str = "invalid-string";

fn check_lexical_refusal<Root: SourceModel>(template: &[u8]) {
    let (prefix, suffix) = std::str::from_utf8(template)
        .unwrap()
        .split_once(MARKER)
        .unwrap();
    assert!(prefix.ends_with('"') && suffix.starts_with('"') && !suffix.contains(MARKER));
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for invalid in [br"\ud800".as_slice(), b"\xff"] {
        let bytes = [prefix.as_bytes(), invalid, suffix.as_bytes()].concat();
        // An unpaired high surrogate fails at the following quote, invalid UTF-8 at its own byte.
        let surrogate = invalid.starts_with(b"\\");
        let expected = prefix.len() + if surrogate { invalid.len() } else { 0 };
        for mode in MODES {
            for error in [
                validate_stored_root::<Root, _>(&bytes, mode, &memory).unwrap_err(),
                validate_stored_root_checked::<Root, _, _>(&bytes, mode, &memory, &|| {
                    Ok::<_, Infallible>(())
                })
                .unwrap_err(),
            ] {
                let StoredRootError::Source {
                    source: SourceError::Lexical { offset, ref source },
                } = error
                else {
                    panic!("expected a lexical refusal before model validation, got {error:?}");
                };
                assert_eq!(offset, expected);
                let cause = error.source().unwrap().source().unwrap();
                assert_eq!(cause.downcast_ref::<justjson::Error>(), Some(source));
                if surrogate {
                    assert!(matches!(source.kind(), ErrorKind::InvalidSurrogate(_)));
                } else {
                    assert!(matches!(source.kind(), ErrorKind::Utf8 { .. }));
                }
                assert_eq!(source.offset(), expected);
            }
            assert_eq!(memory.retained_bytes(), 0);
        }
    }
}

fn check_element<Root: SourceModel>(text: &[u8], pointer: &str) {
    let mut value: Value = serde_json::from_slice(text).unwrap();
    *value.pointer_mut(pointer).unwrap() = serde_json::json!({"input": [MARKER]});
    check_lexical_refusal::<Root>(&serde_json::to_vec(&value).unwrap());
}

#[test]
fn malformed_strings_precede_failed_untagged_elements() {
    check_element::<ClaimContent>(&content_text(), "/element");
    check_element::<Claim>(&claim_text(), "/content/element");
    check_element::<NamespaceEvidence>(&evidence_text(), "/reads/0/selector/fact/element");
}

#[test]
fn malformed_strings_survive_discarded_members_and_invalid_array_entries() {
    check_lexical_refusal::<RunAttestation>(
        br#"{"pass-memory":"invalid-string","pass-memory":"2"}"#,
    );
    let unknown = with_extra_first_member(&selection_text(), "[{", r#"["invalid-string"]"#);
    check_lexical_refusal::<SelectedAnalysisSet>(&unknown);
    check_lexical_refusal::<IntegerValue>(br#"[0,"invalid-string"]"#);
}
