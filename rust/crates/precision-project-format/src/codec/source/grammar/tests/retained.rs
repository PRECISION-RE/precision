use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds, ScopedMemory};

use crate::{SourceError, SourceKind, SourceMode, visit_checked_source, visit_source};

#[test]
fn frame_growth_preserves_the_original_accounting_overflow() {
    let input = b"0 \t[ [ [] ] ]";
    let mode = SourceMode::Subvalue { offset: 1 };
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::PassMemory, u64::MAX);
    let memory = ScopedMemory::new(&bounds);

    // Two frames share the first byte. Growth charges both buffers until the old one is released.
    for (held, offset, additional, visits) in [(u64::MAX, 3, 1, 0), (u64::MAX - 1, 7, 2, 2)] {
        let sibling = memory.reserve(held).unwrap();
        for checked in [false, true] {
            let mut seen = 0;
            let mut visit = || {
                seen += 1;
                Ok::<_, Infallible>(ControlFlow::Continue(()))
            };
            let result = if checked {
                visit_checked_source(
                    input,
                    &memory,
                    mode,
                    &mut || Ok::<_, Infallible>(()),
                    &mut |_| visit(),
                )
            } else {
                visit_source(input, &memory, mode, &mut |_| visit())
            };
            let SourceError::Admission {
                offset: refused,
                source,
            } = result.unwrap_err()
            else {
                panic!("expected frame admission to fail")
            };
            assert_eq!(refused, offset);
            assert_eq!(
                source,
                ResourceBoundError::AccountingOverflow {
                    bound: ResourceBound::PassMemory,
                    current: u64::MAX,
                    additional,
                }
            );
            assert_eq!(seen, visits);
            assert_eq!(memory.retained_bytes(), held);
        }
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn retained_tokens_keep_absolute_boundaries_and_roles_in_both_visitors() {
    let mut bytes = b"[null,".to_vec();
    let mode = SourceMode::Subvalue {
        offset: bytes.len(),
    };
    let mut expected = Vec::new();
    for (spelling, kind, member, depth) in [
        ("{", SourceKind::Object, false, 0),
        (r#""a\"b""#, SourceKind::String, true, 1),
        (":", SourceKind::Colon, false, 1),
        ("[", SourceKind::Array, false, 1),
        ("null", SourceKind::Null, false, 2),
        (",", SourceKind::Comma, false, 2),
        ("false", SourceKind::Boolean, false, 2),
        (",", SourceKind::Comma, false, 2),
        ("-1.25e+2", SourceKind::Number, false, 2),
        (",", SourceKind::Comma, false, 2),
        (r#""é,}]\u0041""#, SourceKind::String, false, 2),
        ("]", SourceKind::ArrayEnd, false, 1),
        ("}", SourceKind::ObjectEnd, false, 0),
    ] {
        bytes.extend_from_slice(b" \r\n\t");
        let start = bytes.len();
        bytes.extend_from_slice(spelling.as_bytes());
        expected.push((start..bytes.len(), kind, member, depth));
    }
    let value = expected[0].0.start..bytes.len();
    // Reading even one more token would fail.
    bytes.extend_from_slice(b" \t\xff");
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let mut events = Vec::new();
    let span = visit_source(&bytes, &memory, mode, &mut |event| {
        events.push((
            event.span,
            SourceKind::from(&event.token),
            event.member_name,
            event.depth,
        ));
        Ok::<_, Infallible>(ControlFlow::Continue(()))
    })
    .unwrap();
    assert_eq!(span, value);
    assert_eq!(events, expected);
    assert_eq!(memory.retained_bytes(), 0);

    events.clear();
    let span = visit_checked_source(
        &bytes,
        &memory,
        mode,
        &mut || Ok::<_, Infallible>(()),
        &mut |event| {
            events.push((
                event.span,
                SourceKind::from(&event.token),
                event.member_name,
                event.depth,
            ));
            Ok::<_, Infallible>(ControlFlow::Continue(()))
        },
    )
    .unwrap();
    assert_eq!(span, value);
    assert_eq!(events, expected);
    assert_eq!(memory.retained_bytes(), 0);
}
