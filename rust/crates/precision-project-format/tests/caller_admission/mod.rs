mod constants;
mod consumer_error;
#[path = "../support/recording_admission.rs"]
mod recording_admission;

use std::cell::Cell;
use std::ops::ControlFlow;

use precision_project_format::{ModelSourceError, SourceDocument, SourceError};
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

use constants::{ERROR_BYTES, SIBLING_BYTES};
use consumer_error::ConsumerError;
use recording_admission::RecordingAdmission;

#[test]
fn checked_caller_state_is_admitted_before_consumer_effects() {
    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(SIBLING_BYTES)
        .build();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"true", &memory).unwrap();
    let sibling = memory.reserve(SIBLING_BYTES).unwrap();
    let calls = Cell::new(0);
    let result = document.with_model::<bool, ConsumerError>(&mut |_| {
        calls.set(calls.get() + 1);
        Err(ConsumerError([1; ERROR_BYTES]))
    });
    assert!(
        matches!(
            result,
            Err(ModelSourceError::Source {
                source: SourceError::Admission {
                    offset: 0,
                    source: ResourceBoundError::LimitReached {
                        bound: ResourceBound::PassMemory,
                        limit: SIBLING_BYTES,
                        attempted,
                    },
                },
            }) if attempted >= SIBLING_BYTES + size_of::<ConsumerError>() as u64
        ),
        "checked caller state bypassed its original account: {result:?}"
    );
    assert_eq!(calls.get(), 0);
    assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn admitted_caller_frame_keeps_the_original_error_and_live_sibling() {
    let bounds = ResourceBounds::builder().pass_memory_bytes(4096).build();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"true", &memory).unwrap();
    let sibling = memory.reserve(SIBLING_BYTES).unwrap();
    let result = document.with_model::<bool, ConsumerError>(&mut |_| {
        assert!(memory.retained_bytes() >= SIBLING_BYTES + size_of::<ConsumerError>() as u64);
        Err(ConsumerError([7; ERROR_BYTES]))
    });
    let Err(ModelSourceError::Visitor { source }) = result else {
        panic!("original consumer cause was replaced: {result:?}");
    };
    assert_eq!(source, ConsumerError([7; ERROR_BYTES]));
    assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn success_stop_and_unwind_release_the_caller_frame() {
    let bounds = ResourceBounds::builder().pass_memory_bytes(4096).build();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"true", &memory).unwrap();
    let sibling = memory.reserve(SIBLING_BYTES).unwrap();
    for stop in [false, true] {
        let projected = document
            .with_model::<bool, ConsumerError>(&mut |_| {
                assert!(
                    memory.retained_bytes() >= SIBLING_BYTES + size_of::<ConsumerError>() as u64
                );
                Ok(if stop {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                })
            })
            .unwrap();
        assert_eq!(
            projected,
            if stop {
                precision_wire_model::Projection::Stopped
            } else {
                precision_wire_model::Projection::Completed
            }
        );
        assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
    }
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        document.with_model::<bool, ConsumerError>(&mut |_| {
            assert!(memory.retained_bytes() >= SIBLING_BYTES + size_of::<ConsumerError>() as u64);
            panic!("consumer unwound with its admitted frame")
        })
    }));
    assert!(unwound.is_err());
    assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn one_byte_below_the_complete_caller_frame_refuses_before_effects() {
    let bounds = ResourceBounds::builder().pass_memory_bytes(4096).build();
    let admission = RecordingAdmission::new(&bounds);
    let memory = ScopedMemory::new(&admission);
    let document = SourceDocument::parse(b"true", &memory).unwrap();
    let sibling = memory.reserve(SIBLING_BYTES).unwrap();
    document
        .with_model::<bool, ConsumerError>(&mut |_| Ok(ControlFlow::Continue(())))
        .unwrap();
    let required = admission.peak();
    assert!(required >= SIBLING_BYTES + size_of::<ConsumerError>() as u64);
    let projection_bytes = size_of::<
        Result<
            precision_wire_model::Projection,
            precision_wire_model::ModelProjectionError<
                <bool as precision_wire_model::SourceModel>::Error,
            >,
        >,
    >() as u64;
    assert!(admission.reserved(projection_bytes));
    assert!(admission.reserved_over(
        projection_bytes,
        SIBLING_BYTES + size_of::<ConsumerError>() as u64,
    ));
    eprintln!("complete caller workspace with sibling: {required} bytes");
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);

    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(required - 1)
        .build();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"true", &memory).unwrap();
    let sibling = memory.reserve(SIBLING_BYTES).unwrap();
    let calls = Cell::new(0);
    let result = document.with_model::<bool, ConsumerError>(&mut |_| {
        calls.set(calls.get() + 1);
        Ok(ControlFlow::Continue(()))
    });
    assert!(matches!(
        result,
        Err(ModelSourceError::Source {
            source: SourceError::Admission {
                offset: 0,
                source: ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit,
                    attempted,
                },
            },
        }) if limit == required - 1 && attempted == required
    ));
    assert_eq!(calls.get(), 0);
    assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}
