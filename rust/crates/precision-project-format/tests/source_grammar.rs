//! Charged grammar differentials and resource limits.

#![forbid(unsafe_code)]
#![cfg(test)]

use std::convert::Infallible;
use std::ops::ControlFlow;

use justjson::ErrorKind;
use justjson::parser::Parser;
use precision_project_format::{SourceError, SourceMode, visit_source};
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use proptest::prelude::*;

#[path = "support/pass_memory.rs"]
mod pass_memory;

/// Nesting of the content of the depth ceiling: far past what the first byte of the grammar's frames holds.
const IGNORED_DEPTH: usize = 64;

fn accepted(bytes: &[u8]) -> bool {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let outcome = visit_source(bytes, &memory, SourceMode::Document, &mut |_| {
        Ok::<_, Infallible>(ControlFlow::Continue(()))
    });
    assert_eq!(memory.retained_bytes(), 0);
    match outcome {
        Ok(_) => true,
        Err(SourceError::Lexical { .. } | SourceError::Grammar(_)) => false,
        Err(error) => panic!("differential cannot classify resource or caller refusal: {error:?}"),
    }
}

fn json_values() -> impl Strategy<Value = serde_json::Value> {
    let leaf = prop_oneof![
        Just(serde_json::Value::Null),
        any::<bool>().prop_map(serde_json::Value::Bool),
        any::<i64>().prop_map(|value| serde_json::Value::Number(value.into())),
        ".{0,32}".prop_map(serde_json::Value::String),
    ];
    leaf.prop_recursive(8, 256, 16, |inner| {
        prop_oneof![
            proptest::collection::vec(inner.clone(), 0..16).prop_map(serde_json::Value::Array),
            proptest::collection::btree_map(".{0,16}", inner, 0..16)
                .prop_map(|members| serde_json::Value::Object(members.into_iter().collect())),
        ]
    })
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: Some(Box::new(proptest::test_runner::FileFailurePersistence::WithSource("regressions"))), ..ProptestConfig::default() })]
    #[test]
    fn generated_values_and_byte_mutations_match_independent_parsers(
        value in json_values(), replacement in any::<u8>(), position in any::<usize>()
    ) {
        let mut bytes = serde_json::to_vec(&value).unwrap();
        prop_assert!(accepted(&bytes));
        prop_assert!(Parser::validate_json_bytes(&bytes).is_ok());
        let index = position % bytes.len();
        bytes[index] = replacement;
        let expected = serde_json::from_slice::<serde_json::Value>(&bytes).is_ok();
        prop_assert_eq!(accepted(&bytes), expected, "mutated bytes: {:?}", bytes);
        prop_assert_eq!(accepted(&bytes), Parser::validate_json_bytes(&bytes).is_ok());
    }

    #[test]
    fn arbitrary_short_bytes_match_lexical_and_grammar_acceptance(bytes in proptest::collection::vec(any::<u8>(), 0..256)) {
        prop_assert_eq!(accepted(&bytes), Parser::validate_json_bytes(&bytes).is_ok());
        prop_assert_eq!(accepted(&bytes), serde_json::from_slice::<serde_json::Value>(&bytes).is_ok());
    }
}

#[test]
fn parser_structural_classes_are_separate_from_its_historical_offsets() {
    for (bytes, expected) in [
        (b"[1,]".as_slice(), ErrorKind::IllegalTrailingComma),
        (b"[1 2]", ErrorKind::ExpectedCommaOrEndOfArray),
        (b"{\"a\" 1}", ErrorKind::ExpectedColon),
        (b"{\"a\":1 \"b\":2}", ErrorKind::ExpectedCommaOrEndOfObject),
        (b"true false", ErrorKind::TrailingNonWhitespace),
    ] {
        assert!(!accepted(bytes));
        assert_eq!(
            Parser::validate_json_bytes(bytes).unwrap_err().kind(),
            &expected
        );
    }
}

#[test]
fn parser_and_typed_depth_classes_do_not_limit_the_charged_ignored_driver() {
    for (depth, parser_accepts, typed_accepts) in
        [(127, true, true), (128, true, false), (129, false, false)]
    {
        let mut bytes = vec![b'['; depth];
        bytes.push(b'0');
        bytes.extend(std::iter::repeat_n(b']', depth));
        assert!(accepted(&bytes));
        assert_eq!(Parser::validate_json_bytes(&bytes).is_ok(), parser_accepts);
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&bytes).is_ok(),
            typed_accepts
        );
    }
}

#[test]
fn ignored_depth_refusal_is_a_resource_result_instead_of_a_grammar_verdict() {
    let visit = |bytes: &[u8], bounds: &ResourceBounds| {
        let memory = ScopedMemory::new(bounds);
        let outcome = visit_source(bytes, &memory, SourceMode::Document, &mut |_| {
            Ok::<_, Infallible>(ControlFlow::Continue(()))
        });
        assert_eq!(memory.retained_bytes(), 0);
        outcome.map(drop)
    };
    let deep = format!("{}{}", "[".repeat(IGNORED_DEPTH), "]".repeat(IGNORED_DEPTH));
    let least = pass_memory::least_pass_memory(|bounds| visit(deep.as_bytes(), bounds).is_ok());
    let below = ResourceBounds::builder()
        .pass_memory_bytes(least - 1)
        .build();
    assert!(
        visit(b"[]", &below).is_ok(),
        "the refusal below comes from the depth"
    );
    // The second document is wrong past the depth the ceiling holds: the ceiling answers, not the grammar.
    let wrong = format!(
        "{}}}{}",
        "[".repeat(IGNORED_DEPTH),
        "]".repeat(IGNORED_DEPTH - 1)
    );
    assert!(matches!(
        visit(wrong.as_bytes(), &ResourceBounds::default()),
        Err(SourceError::Grammar(_))
    ));
    for bytes in [deep.as_bytes(), wrong.as_bytes()] {
        let outcome = visit(bytes, &below);
        assert!(
            matches!(
                &outcome,
                Err(SourceError::Admission {
                    source: ResourceBoundError::LimitReached {
                        bound: ResourceBound::PassMemory,
                        limit,
                        attempted,
                    },
                    ..
                }) if *limit == least - 1 && *attempted == least
            ),
            "{outcome:?}"
        );
    }
}

#[test]
fn huge_numeric_exponents_remain_lexical_values_before_typed_conversion() {
    let bytes = b"9e23372036854775807";
    assert!(accepted(bytes));
    assert!(Parser::validate_json_bytes(bytes).is_ok());
    assert!(serde_json::from_slice::<serde::de::IgnoredAny>(bytes).is_ok());
    println!(
        "arbitrary_precision_value={:?}",
        serde_json::from_slice::<serde_json::Value>(bytes)
    );
    println!("typed_f64={:?}", serde_json::from_slice::<f64>(bytes));
}

fn lexical_error(bytes: &[u8]) -> justjson::Error {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    match visit_source(bytes, &memory, SourceMode::Document, &mut |_| {
        Ok::<_, Infallible>(ControlFlow::Continue(()))
    }) {
        Err(SourceError::Lexical { source, .. }) => source,
        other => panic!("expected a lexical refusal, got {other:?}"),
    }
}

#[test]
fn lone_surrogates_and_invalid_utf8_keep_distinct_lexical_causes() {
    let surrogate = lexical_error(br#""\ud800""#);
    let utf8 = lexical_error(b"\"\xff\"");
    assert!(
        matches!(surrogate.kind(), ErrorKind::InvalidSurrogate(_)),
        "a lone surrogate is an invalid surrogate, got {:?}",
        surrogate.kind()
    );
    assert!(
        matches!(utf8.kind(), ErrorKind::Utf8 { .. }),
        "invalid UTF-8 is a UTF-8 cause, got {:?}",
        utf8.kind()
    );
}

#[test]
fn ten_thousand_nested_containers_use_constant_native_stack() {
    const SMALL_THREAD_STACK_BYTES: usize = 64 * 1024;
    const NESTING: usize = 10_000;
    let outcome = std::thread::Builder::new()
        .stack_size(SMALL_THREAD_STACK_BYTES)
        .spawn(|| {
            let bounds = ResourceBounds::default();
            let memory = ScopedMemory::new(&bounds);
            let mut bytes = vec![b'['; NESTING];
            bytes.extend(std::iter::repeat_n(b']', NESTING));
            visit_source(&bytes, &memory, SourceMode::Document, &mut |_| {
                Ok::<_, Infallible>(ControlFlow::Continue(()))
            })
            .map(|span| span.len())
            .map_err(|error| format!("{error:?}"))
        })
        .unwrap()
        .join()
        .expect("the grammar must not overflow a 64 KiB native stack");
    assert_eq!(outcome, Ok(2 * NESTING));
}

fn lexical_offset(bytes: &[u8]) -> usize {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    match visit_source(bytes, &memory, SourceMode::Document, &mut |_| {
        Ok::<_, Infallible>(ControlFlow::Continue(()))
    }) {
        Err(SourceError::Lexical { offset, .. }) => offset,
        other => panic!("expected a lexical refusal, got {other:?}"),
    }
}

#[test]
fn lexical_offsets_identify_the_first_invalid_prefix_byte() {
    // A lone high surrogate is refused at the byte after its six-byte escape.
    assert_eq!(lexical_offset(br#""\ud800""#), 7);
    // An invalid UTF-8 byte is refused at its own position inside the string.
    assert_eq!(lexical_offset(b"\"\xff\""), 1);
}

#[test]
fn document_span_starts_and_ends_at_the_value_not_its_surrounding_whitespace() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let span = visit_source(b" \t\r\n[1] \n", &memory, SourceMode::Document, &mut |_| {
        Ok::<_, Infallible>(ControlFlow::Continue(()))
    })
    .unwrap();
    assert_eq!(span, 4..7);
}
