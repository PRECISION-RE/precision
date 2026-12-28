use std::ops::ControlFlow;

use precision_project_format::{SourceDocument, SourceError};
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

mod empty_root;

#[test]
fn source_pass_refuses_before_consumer_effects_when_its_original_account_is_full() {
    let bounds = ResourceBounds::builder().pass_memory_bytes(32).build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let document = SourceDocument::parse(b"7", &memory).unwrap();
    let mut calls = 0;
    let outcome = document.project(&mut |_, _| {
        calls += 1;
        ControlFlow::Continue(())
    });
    assert!(
        matches!(outcome, Err(SourceError::Admission {
        source: ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            limit: 32,
            attempted,
        },
        ..
    }) if attempted > 32),
        "unadmitted source pass reached its consumer: {outcome:?}"
    );
    assert_eq!(calls, 0);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn model_pass_refuses_before_consumer_effects_and_can_be_retried_after_release() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"7", &memory).unwrap();
    let limit = bounds.limit(ResourceBound::PassMemory);
    let sibling = memory.reserve(limit).unwrap();
    let mut calls = 0;
    let outcome = document.with_model::<u8, std::convert::Infallible>(&mut |_| {
        calls += 1;
        Ok(ControlFlow::Continue(()))
    });
    assert!(
        matches!(outcome, Err(precision_project_format::ModelSourceError::Source {
        source: SourceError::Admission { source: ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: actual, attempted }, .. }
    }) if actual == limit && attempted > limit)
    );
    assert_eq!(calls, 0);
    assert_eq!(memory.retained_bytes(), limit);
    drop(sibling);
    assert_eq!(
        document
            .with_model::<u8, std::convert::Infallible>(&mut |_| {
                calls += 1;
                assert!(memory.retained_bytes() > 0);
                Ok(ControlFlow::Continue(()))
            })
            .unwrap(),
        precision_wire_model::Projection::Completed
    );
    assert_eq!(calls, 1);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn source_and_model_passes_release_their_own_state_after_stop_and_consumer_panic() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"7", &memory).unwrap();
    let sibling = memory.reserve(32).unwrap();
    for model in [false, true] {
        let outcome = if model {
            document
                .with_model::<u8, std::convert::Infallible>(&mut |_| {
                    assert!(memory.retained_bytes() > 32);
                    Ok(ControlFlow::Break(()))
                })
                .unwrap()
        } else {
            document
                .project(&mut |_, _| {
                    assert!(memory.retained_bytes() > 32);
                    ControlFlow::Break(())
                })
                .unwrap()
        };
        assert_eq!(outcome, precision_wire_model::Projection::Stopped);
        assert_eq!(memory.retained_bytes(), 32);
        let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if model {
                let _ = document.with_model::<u8, std::convert::Infallible>(&mut |_| {
                    panic!("model consumer unwind")
                });
            } else {
                let _ = document.project(&mut |_, _| panic!("source consumer unwind"));
            }
        }));
        assert!(panic.is_err());
        assert_eq!(memory.retained_bytes(), 32);
    }
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn pending_occurrence_precedes_outer_model_admission_on_a_saturated_original_account() {
    use precision_project_format::ModelSourceError;
    use precision_wire_model::{
        ProjectionError, SourceNode, project, visit_source_element_identities,
    };
    use std::convert::Infallible;

    let bounds = ResourceBounds::builder().pass_memory_bytes(32).build();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"7", &memory).unwrap();
    let sibling = memory.reserve(32).unwrap();
    let outer_bounds = ResourceBounds::default();
    let outer_memory = ScopedMemory::new(&outer_bounds);
    let outer_document = SourceDocument::parse(b"[0,0,0,0,0,0,0,0]", &outer_memory).unwrap();
    let mut occurrence = 0;
    let projected = outer_document.project(&mut |_, root| {
        let SourceNode::Sequence(sequence) = root else {
            panic!("sequence fixture")
        };
        let visited = visit_source_element_identities(sequence, &mut |_| {
            let index = occurrence;
            occurrence += 1;
            if index == 7 {
                assert_eq!(
                    project(&empty_root::EmptyRoot, &mut |_| panic!(
                        "empty root consumer"
                    )),
                    Err(ProjectionError::ZeroRoot)
                );
                let outcome = document.with_model::<u8, Infallible>(&mut |_| {
                    panic!("pending failure prevents model work")
                });
                assert!(
                    matches!(
                        outcome,
                        Err(ModelSourceError::Source {
                            source: SourceError::Occurrence {
                                index: 7,
                                source: ProjectionError::ZeroRoot
                            }
                        })
                    ),
                    "{outcome:?}"
                );
                let outcome =
                    document.project(&mut |_, _| panic!("pending failure prevents source work"));
                assert!(matches!(
                    outcome,
                    Err(SourceError::Projection {
                        source: ProjectionError::ZeroRoot
                    })
                ));
            }
            Ok::<_, Infallible>(ControlFlow::Continue(()))
        });
        assert!(visited.is_err());
        ControlFlow::Break(())
    });
    assert!(matches!(
        projected,
        Err(SourceError::Projection {
            source: ProjectionError::ZeroRoot
        })
    ));
    assert_eq!(occurrence, 8);
    assert_eq!(memory.retained_bytes(), 32);
    assert_eq!(outer_memory.retained_bytes(), 0);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}
