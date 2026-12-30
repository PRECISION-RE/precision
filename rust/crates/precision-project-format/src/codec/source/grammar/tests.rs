mod retained;

use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

use super::{Expectation, SourceKind, SourceMode, visit_source, visit_source_reporting};
use crate::codec::SourceError;
use precision_resource_bounds::ScopedMemory;

#[test]
fn an_original_member_refusal_keeps_its_offset_and_stops_the_grammar() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let limit = bounds.limit(ResourceBound::PassMemory);
    let mut visits = 0;
    let failure = visit_source_reporting(
        br#"{"first":0,"second":1}"#,
        &memory,
        SourceMode::Document,
        &mut |event| {
            visits += 1;
            if event.member_name {
                let _frame = memory.reserve(limit).map_err(|source| SourceError::<
                    _,
                    Infallible,
                >::Admission {
                    offset: event.span.start,
                    source,
                })?;
            }
            Ok(ControlFlow::Continue(()))
        },
    )
    .unwrap_err();
    assert!(matches!(
        failure,
        SourceError::Admission {
            offset: 1,
            source: ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: actual,
                attempted,
            },
        } if actual == limit && attempted > limit
    ));
    assert_eq!(visits, 2);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn checked_grammar_matches_default_events_and_preserves_the_first_checkpoint() {
    use super::visit_checked_source;

    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let bytes = br#" {"name":[1,true,"x"]} "#;
    let mut expected = Vec::new();
    let default_span = visit_source(bytes, &memory, SourceMode::Document, &mut |event| {
        expected.push((
            event.span,
            SourceKind::from(&event.token),
            event.member_name,
            event.depth,
        ));
        Ok::<_, std::io::Error>(ControlFlow::Continue(()))
    })
    .unwrap();
    let mut actual = Vec::new();
    let checked_span = visit_checked_source(
        bytes,
        &memory,
        SourceMode::Document,
        &mut || Ok::<_, std::io::Error>(()),
        &mut |event| {
            actual.push((
                event.span,
                SourceKind::from(&event.token),
                event.member_name,
                event.depth,
            ));
            Ok::<_, Infallible>(ControlFlow::Continue(()))
        },
    )
    .unwrap();
    assert_eq!(checked_span, default_span);
    assert_eq!(actual, expected);
    let mut visits = 0;
    let mut checkpoints = 0;
    let long = format!("[\"{}\"]", "a".repeat(1024));
    let failure = visit_checked_source(
        long.as_bytes(),
        &memory,
        SourceMode::Document,
        &mut || {
            checkpoints += 1;
            if checkpoints == 40 {
                Err(std::io::Error::from(std::io::ErrorKind::TimedOut))
            } else {
                Ok(())
            }
        },
        &mut |_| {
            visits += 1;
            Ok::<_, Infallible>(ControlFlow::Continue(()))
        },
    )
    .unwrap_err();
    assert!(
        matches!(failure, SourceError::Checkpoint { source, .. } if source.kind() == std::io::ErrorKind::TimedOut)
    );
    assert_eq!(visits, 1);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn checked_document_stops_during_trailing_whitespace_before_completion() {
    use super::visit_checked_source;
    use std::cell::Cell;

    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let delivered = Cell::new(false);
    let trailing_checks = Cell::new(0);
    let source = format!("0{}", " ".repeat(1024));
    let failure = visit_checked_source(
        source.as_bytes(),
        &memory,
        SourceMode::Document,
        &mut || {
            if delivered.get() {
                trailing_checks.set(trailing_checks.get() + 1);
                if trailing_checks.get() == 8 {
                    return Err(std::io::Error::from(std::io::ErrorKind::TimedOut));
                }
            }
            Ok(())
        },
        &mut |_| {
            delivered.set(true);
            Ok::<_, Infallible>(ControlFlow::Continue(()))
        },
    )
    .unwrap_err();
    assert!(
        matches!(failure, SourceError::Checkpoint { source, .. } if source.kind() == std::io::ErrorKind::TimedOut)
    );
    assert_eq!(trailing_checks.get(), 8);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn whole_document_and_one_value_have_distinct_endpoints() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let bytes = r#"  {"k": [true, null, "é"]} , false"#.as_bytes();
    let mut events = Vec::new();
    let span = visit_source(
        bytes,
        &memory,
        SourceMode::Subvalue { offset: 0 },
        &mut |event| {
            events.push((event.span, event.member_name, event.depth));
            Ok::<_, Infallible>(ControlFlow::Continue(()))
        },
    )
    .unwrap();
    assert_eq!(
        &bytes[span.clone()],
        r#"{"k": [true, null, "é"]}"#.as_bytes()
    );
    assert_eq!(events[0], (2..3, false, 0));
    assert_eq!(events[1], (3..6, true, 1));
    let error = visit_source(bytes, &memory, SourceMode::Document, &mut |_| {
        Ok::<_, Infallible>(ControlFlow::Continue(()))
    })
    .unwrap_err();
    assert!(
        matches!(error, SourceError::Grammar(cause) if cause.expected == Expectation::End && cause.found == SourceKind::Comma && cause.offset == span.end + 1)
    );
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn malformed_prefixes_keep_exact_grammar_detection_points() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for (bytes, offset) in [
        (b"".as_slice(), 0),
        (b"[", 1),
        (b"[1,]", 3),
        (b"[1 2]", 3),
        (b"{\"a\" 0}", 5),
        (b"{\"a\":0,}", 7),
        (b"00", 1),
        (b"true false", 5),
        (b"{]", 1),
    ] {
        let error = visit_source(bytes, &memory, SourceMode::Document, &mut |_| {
            Ok::<_, Infallible>(ControlFlow::Continue(()))
        })
        .unwrap_err();
        assert!(
            matches!(error, SourceError::Grammar(cause) if cause.offset == offset),
            "{bytes:?}: {error:?}"
        );
    }
}

#[test]
fn explicit_stop_and_typed_caller_failure_do_not_validate_the_suffix() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let stopped = visit_source(
        b"[null,invalid]",
        &memory,
        SourceMode::Document,
        &mut |_| Ok::<_, Infallible>(ControlFlow::Break(())),
    );
    assert!(matches!(stopped, Err(SourceError::Stopped { offset: 0 })));
    let failed = visit_source(
        b"[null,invalid]",
        &memory,
        SourceMode::Document,
        &mut |_| Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof)),
    );
    assert!(
        matches!(failed, Err(SourceError::Visitor { offset: 0, source }) if source.kind() == std::io::ErrorKind::UnexpectedEof)
    );
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn final_token_delivery_precedes_document_suffix_validation() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let input = b"0 false";
    let stopped = visit_source(input, &memory, SourceMode::Document, &mut |_| {
        Ok::<_, Infallible>(ControlFlow::Break(()))
    });
    assert!(matches!(stopped, Err(SourceError::Stopped { offset: 0 })));
    let failed = visit_source(input, &memory, SourceMode::Document, &mut |_| {
        Err(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(failed, Err(SourceError::Visitor { offset: 0, source }) if source.kind() == std::io::ErrorKind::Interrupted)
    );
    let completed = visit_source(input, &memory, SourceMode::Document, &mut |_| {
        Ok::<_, Infallible>(ControlFlow::Continue(()))
    });
    assert!(
        matches!(completed, Err(SourceError::Grammar(source)) if source.offset == 2 && source.expected == Expectation::End && source.found == SourceKind::Boolean)
    );
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn capacity_is_admitted_before_the_open_token_reaches_the_visitor() {
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::PassMemory, 0);
    let memory = ScopedMemory::new(&bounds);
    let mut visits = 0;
    let mut outcome = None;
    let allocation = allocation_counter::measure(|| {
        outcome = Some(visit_source(
            b"[]",
            &memory,
            SourceMode::Document,
            &mut |_| {
                visits += 1;
                Ok::<_, Infallible>(ControlFlow::Continue(()))
            },
        ));
    });
    assert_eq!(allocation.count_total, 0);
    assert_eq!(allocation.bytes_max, 0);
    let error = outcome.unwrap().unwrap_err();
    assert!(
        matches!(error, SourceError::Admission { offset: 0, source: ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: 0, attempted } } if attempted == size_of::<super::container_state::ContainerState>() as u64)
    );
    assert_eq!(visits, 0);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn shared_reservations_include_live_outer_scratch_and_release_on_unwind() {
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::PassMemory, 3);
    let memory = ScopedMemory::new(&bounds);
    let held = memory.reserve(3).unwrap();
    let refused = visit_source(b"[]", &memory, SourceMode::Document, &mut |_| {
        Ok::<_, Infallible>(ControlFlow::Continue(()))
    });
    assert!(matches!(
        refused,
        Err(SourceError::Admission {
            source: ResourceBoundError::LimitReached { attempted: 4, .. },
            ..
        })
    ));
    drop(held);
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = visit_source(b"[0]", &memory, SourceMode::Document, &mut |_| -> Result<
            ControlFlow<()>,
            Infallible,
        > {
            panic!("visitor unwind")
        });
    }));
    assert!(caught.is_err());
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn ten_thousand_containers_use_the_existing_memory_bound_without_a_depth_cap() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let mut bytes = vec![b'['; 10_000];
    bytes.extend(std::iter::repeat_n(b']', 10_000));
    let mut tokens = 0;
    let span = visit_source(&bytes, &memory, SourceMode::Document, &mut |_| {
        tokens += 1;
        Ok::<_, Infallible>(ControlFlow::Continue(()))
    })
    .unwrap();
    assert_eq!(span, 0..bytes.len());
    assert_eq!(tokens, 20_000);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn allocator_layout_peak_stays_inside_admitted_simultaneous_capacity() {
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::PassMemory, 30_000);
    let memory = ScopedMemory::new(&bounds);
    let mut bytes = vec![b'['; 10_000];
    bytes.extend(std::iter::repeat_n(b']', 10_000));
    let measured = allocation_counter::measure(|| {
        visit_source(&bytes, &memory, SourceMode::Document, &mut |_| {
            Ok::<_, Infallible>(ControlFlow::Continue(()))
        })
        .unwrap();
    });
    assert!(measured.bytes_max > 0);
    assert!(measured.bytes_max <= bounds.limit(ResourceBound::PassMemory));
    assert_eq!(measured.bytes_current, 0);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn combined_growth_refusal_includes_old_new_and_other_live_capacity() {
    let frame = size_of::<u8>() as u64;
    for (limit, held_bytes, attempted) in [(frame, 0, frame * 3), (frame * 2, frame, frame * 4)] {
        let mut bounds = ResourceBounds::default();
        bounds.set_limit(ResourceBound::PassMemory, limit);
        let memory = ScopedMemory::new(&bounds);
        let held = memory.reserve(held_bytes).unwrap();
        // The first allocation covers two levels. The third begins the copy.
        let error = visit_source(b"[[[]]]", &memory, SourceMode::Document, &mut |_| {
            Ok::<_, Infallible>(ControlFlow::Continue(()))
        })
        .unwrap_err();
        let SourceError::Admission { offset, source } = error else {
            panic!("growth must retain its admission cause")
        };
        assert_eq!(offset, 2);
        assert_eq!(
            source,
            ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit,
                attempted
            }
        );
        assert_eq!(memory.retained_bytes(), held_bytes);
        drop(held);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
