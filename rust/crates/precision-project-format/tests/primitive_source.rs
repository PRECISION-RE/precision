//! Borrowed declaration-field models preserve owned schema stages and canonical modes.
#![forbid(unsafe_code)]

use precision_project_format::{
    CompareSink, CountSink, EmissionMode, EmissionSink, HashSink, ModelSourceError, SourceDocument,
    emit_scoped,
};
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use precision_wire_model::{
    CollectionSourceError, ModelProjectionError, Projection, ScalarSourceError, SequenceModelError,
    SourceShape, SourceShapeError,
};
use std::convert::Infallible;
use std::num::IntErrorKind;
use std::ops::ControlFlow;

#[path = "support/source_parity.rs"]
mod source_parity;
use source_parity::parity;

#[test]
fn native_fields_and_nested_optional_sequences_preserve_actual_owned_modes() {
    let modes = [EmissionMode::Record, EmissionMode::Identity];
    parity::<bool>(b"true", &modes);
    parity::<u8>(b"255", &modes);
    parity::<u16>(b"65535", &modes);
    parity::<u32>(b"4294967295", &modes);
    parity::<u64>(b"9007199254740991", &modes);
    parity::<i8>(b"-128", &modes);
    parity::<i16>(b"-32768", &modes);
    parity::<i32>(b"-2147483648", &modes);
    parity::<i64>(b"-9007199254740991", &modes);
    parity::<u128>(b"1", &modes);
    parity::<i128>(b"-1", &modes);
    parity::<u128>(
        b"340282366920938463463374607431768211455",
        &[EmissionMode::Identity],
    );
    parity::<i128>(
        b"-170141183460469231731687303715884105728",
        &[EmissionMode::Identity],
    );
    parity::<String>(br#""a\n\u00e9\uD834\uDD1E\"""#, &modes);
    parity::<Option<u16>>(b"null", &modes);
    parity::<Option<u16>>(b"65535", &modes);
    parity::<Vec<Vec<Option<u16>>>>(b"[[],[null,1,65535]]", &modes);
    parity::<Vec<Option<String>>>(br#"[null,"","\u0061"]"#, &modes);
}

#[test]
fn complete_element_validation_precedes_the_first_consumer_and_preserves_nested_numeric_cause() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let bytes = br#"[1,256,"x"]"#;
    assert!(serde_json::from_slice::<Vec<u8>>(bytes).is_err());
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let mut effects = 0;
    let error = document
        .with_model::<Vec<u8>, Infallible>(&mut |_| {
            effects += 1;
            Ok(ControlFlow::Continue(()))
        })
        .unwrap_err();
    let ModelSourceError::Domain {
        source:
            SequenceModelError::Elements(CollectionSourceError::Element {
                index: 1,
                source:
                    ModelProjectionError::Domain {
                        source: ScalarSourceError::Integer { target, source },
                    },
            }),
    } = error
    else {
        panic!("first original element conversion: {error:?}")
    };
    assert_eq!(target, "u8");
    assert_eq!(source.kind(), &IntErrorKind::PosOverflow);
    assert_eq!(effects, 0);
    let document = SourceDocument::parse(b"0", &memory).unwrap();
    let error = document
        .with_model::<bool, Infallible>(&mut |_| panic!("wrong source kind"))
        .unwrap_err();
    assert!(matches!(
        error,
        ModelSourceError::Domain {
            source: ScalarSourceError::Shape(SourceShapeError::Mismatch {
                expected: SourceShape::Boolean,
                found: SourceShape::Number
            })
        }
    ));
}

#[test]
fn nested_sequence_stop_unwind_and_fresh_reuse_release_all_source_workspace() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(br#"[["a",null],["b"]]"#, &memory).unwrap();
    assert_eq!(
        document
            .with_model::<Vec<Vec<Option<String>>>, Infallible>(&mut |_| Ok(ControlFlow::Break(())))
            .unwrap(),
        Projection::Stopped
    );
    assert_eq!(memory.retained_bytes(), 0);
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = document.with_model::<Vec<Vec<Option<String>>>, Infallible>(&mut |_| {
            panic!("source callback unwind")
        });
    }));
    assert!(unwound.is_err());
    assert_eq!(memory.retained_bytes(), 0);
    assert_eq!(
        document
            .with_model::<Vec<Vec<Option<String>>>, Infallible>(&mut |_| Ok(ControlFlow::Continue(
                ()
            )))
            .unwrap(),
        Projection::Completed
    );
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn huge_escaped_string_field_stays_borrowed_through_validation_count_hash_and_comparison() {
    let decoded = "a".repeat(100_000);
    let source = format!(r#""{}""#, r"\u0061".repeat(100_000));
    let expected = serde_json::to_vec(&decoded).unwrap();
    let mut expected_hash = HashSink::new();
    expected_hash.accept(&expected).unwrap();
    let expected_hash = expected_hash.finish();
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::PassMemory, 4096);
    let memory = ScopedMemory::new(&bounds);
    let measured = allocation_counter::measure(|| {
        let document = SourceDocument::parse(source.as_bytes(), &memory).unwrap();
        document
            .with_model::<String, Infallible>(&mut |value| {
                let mut count = CountSink::default();
                emit_scoped(value, EmissionMode::Record, &mut count).unwrap();
                assert_eq!(count.count(), expected.len() as u64);
                let mut hash = HashSink::new();
                emit_scoped(value, EmissionMode::Record, &mut hash).unwrap();
                assert_eq!(hash.finish(), expected_hash);
                let mut compare = CompareSink::new(&expected);
                emit_scoped(value, EmissionMode::Record, &mut compare).unwrap();
                compare.finish().unwrap();
                Ok(ControlFlow::Continue(()))
            })
            .unwrap();
    });
    assert!(source.len() > usize::try_from(bounds.limit(ResourceBound::PassMemory)).unwrap());
    assert!(
        measured.bytes_max <= bounds.limit(ResourceBound::PassMemory),
        "requested/Layout peak: {measured:?}"
    );
    assert_eq!(memory.retained_bytes(), 0);
    eprintln!(
        "escaped string requested/Layout peak {} bytes, {} allocations",
        measured.bytes_max, measured.count_total
    );
}

#[test]
fn negative_zero_matches_the_actual_width_specific_owned_decoder() {
    macro_rules! parity_zero { ($($scalar:ty),+) => { $(
        let owned = serde_json::from_slice::<$scalar>(b"-0");
        let bounds = ResourceBounds::default(); let memory = ScopedMemory::new(&bounds);
        let document = SourceDocument::parse(b"-0", &memory).unwrap();
        let mut effects = 0;
        let source = document.with_model::<$scalar, Infallible>(&mut |_| { effects += 1; Ok(ControlFlow::Continue(())) });
        eprintln!("negative zero {}: owned={owned:?}, source={source:?}", stringify!($scalar));
        assert_eq!(source.is_ok(), owned.is_ok(), "{} negative zero acceptance", stringify!($scalar));
        match stringify!($scalar) {
            "i128" => { assert_eq!(effects, 1); assert_eq!(source.unwrap(), Projection::Completed); }
            "u128" => {
                assert_eq!(effects, 0);
                let ModelSourceError::Domain { source: ScalarSourceError::Integer { target, source } } = source.unwrap_err() else { panic!("dedicated unsigned128 cause") };
                assert_eq!(target, "u128"); assert_eq!(source.kind(), &IntErrorKind::InvalidDigit);
            }
            target => {
                assert_eq!(effects, 0);
                assert!(matches!(source, Err(ModelSourceError::Domain { source: ScalarSourceError::NegativeZero { target: actual } }) if actual == target));
            }
        }
    )+ }; }
    parity_zero!(u8, u16, u32, u64, u128, i8, i16, i32, i64, i128);
    assert_eq!(serde_json::from_slice::<i128>(b"-0").unwrap(), 0);
    parity::<i128>(b"-0", &[EmissionMode::Record, EmissionMode::Identity]);
}
