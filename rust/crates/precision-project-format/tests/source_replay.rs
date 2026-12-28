//! Scoped source replay and original failure transport.

#![forbid(unsafe_code)]
#![cfg(test)]

use std::ops::ControlFlow;

use precision_project_format::{SourceDocument, SourceError};
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_wire_model::{Projection, SourceNode, WireText, project_source};

#[path = "support/recording_admission.rs"]
mod recording_admission;

fn replay_children<A: precision_resource_bounds::ResourceAdmission + ?Sized>(
    memory: &ScopedMemory<'_, A>,
    effects: &mut usize,
) -> Result<Projection, SourceError<A::Error, std::convert::Infallible>> {
    let document = SourceDocument::parse(b"[null,false]", memory)?;
    document.project(&mut |_, root| {
        let SourceNode::Sequence(sequence) = root else {
            panic!("sequence root")
        };
        sequence.visit_source_elements(&mut |_| {
            *effects += 1;
            ControlFlow::Continue(())
        })
    })
}

fn text(text: WireText<'_>) -> String {
    match text {
        WireText::Utf8(text) => text.to_owned(),
        WireText::Characters(source) => {
            let mut decoded = String::new();
            assert!(
                source
                    .visit_characters(&mut |character| {
                        decoded.push(character);
                        ControlFlow::Continue(())
                    })
                    .is_continue()
            );
            assert_eq!(decoded.len(), source.utf8_len());
            decoded
        }
    }
}

#[test]
fn object_replay_preserves_decoded_names_duplicates_and_scoped_child_identity() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let bytes = br#" {"\u0061":[1,{"nested":true}],"a":"\uD834\uDD1E","last":null} "#;
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let mut names = Vec::new();
    let mut numbers = Vec::new();
    assert_eq!(
        document
            .project(&mut |_, root| {
                let SourceNode::Object(object) = root else {
                    panic!("object root")
                };
                object.visit_source_members(&mut |name, value| {
                    names.push(text(name));
                    assert_eq!(
                        project_source(value, &mut |node| {
                            match node {
                                SourceNode::Sequence(sequence) => {
                                    let mut count = 0;
                                    let flow = sequence.visit_source_elements(&mut |element| {
                                        count += 1;
                                        assert_eq!(
                                            project_source(element, &mut |node| {
                                                if let SourceNode::Number(number) = node {
                                                    numbers.push(number.to_owned());
                                                }
                                                ControlFlow::Continue(())
                                            })
                                            .unwrap(),
                                            Projection::Completed
                                        );
                                        ControlFlow::Continue(())
                                    });
                                    assert_eq!(count, 2);
                                    assert!(flow.is_continue());
                                }
                                SourceNode::Text(value) => assert_eq!(text(value), "𝄞"),
                                SourceNode::Null => {}
                                _ => panic!("unexpected child kind"),
                            }
                            ControlFlow::Continue(())
                        })
                        .unwrap(),
                        Projection::Completed
                    );
                    ControlFlow::Continue(())
                })
            })
            .unwrap(),
        Projection::Completed
    );
    assert_eq!(names, ["a", "a", "last"]);
    assert_eq!(numbers, ["1"]);
    assert_eq!(document.span(), 1..bytes.len() - 1);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn nested_replay_refusal_preserves_the_actual_combined_resource_cause() {
    let calibration_bounds = ResourceBounds::default();
    let calibration = recording_admission::RecordingAdmission::new(&calibration_bounds);
    let calibration_memory = ScopedMemory::new(&calibration);
    assert_eq!(
        replay_children(&calibration_memory, &mut 0).unwrap(),
        Projection::Completed
    );
    assert_eq!(calibration_memory.retained_bytes(), 0);
    let limit = calibration.maximum_retained_before(1).unwrap();
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::PassMemory, limit);
    let memory = ScopedMemory::new(&bounds);
    let mut effects = 0;
    let error = replay_children(&memory, &mut effects).unwrap_err();
    assert!(matches!(
        error,
        SourceError::Admission {
            offset: 0,
            source: ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: actual,
                attempted
            }
        } if actual == limit && attempted == limit + 1
    ));
    assert_eq!(effects, 0);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn source_stop_and_unwind_release_nested_replay_state_without_eager_children() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"[null,false,true]", &memory).unwrap();
    let mut effects = 0;
    assert_eq!(
        document
            .project(&mut |_, root| {
                let SourceNode::Sequence(sequence) = root else {
                    panic!("sequence root")
                };
                sequence.visit_source_elements(&mut |_| {
                    effects += 1;
                    ControlFlow::Break(())
                })
            })
            .unwrap(),
        Projection::Stopped
    );
    assert_eq!(effects, 1);
    assert_eq!(memory.retained_bytes(), 0);
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = document.project(&mut |_, _| panic!("scoped source callback"));
    }));
    assert!(caught.is_err());
    assert_eq!(memory.retained_bytes(), 0);
    assert_eq!(
        document
            .project(&mut |_, _| ControlFlow::Continue(()))
            .unwrap(),
        Projection::Completed
    );
}

macro_rules! model_producer {
    ($name:ident, $body:expr) => {
        struct $name;
        impl precision_wire_model::SourceModel for $name {
            type Error = std::convert::Infallible;
            fn visit_source_failure_diagnostics(
                source: &mut Self::Error,
                _: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
            ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
            {
                match *source {}
            }
            fn with_source(
                _operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
                _source: SourceNode<'_>,
                visitor: &mut precision_wire_model::ModelVisitor<'_>,
            ) -> Result<Projection, Self::Error> {
                ($body)(visitor)
            }
        }
    };
}
model_producer!(
    ZeroModel,
    |_visitor: &mut precision_wire_model::ModelVisitor<'_>| Ok(Projection::Completed)
);
model_producer!(
    TwiceModel,
    |visitor: &mut precision_wire_model::ModelVisitor<'_>| {
        let _ = visitor(&0_u8);
        let _ = visitor(&1_u8);
        Ok(Projection::Completed)
    }
);
model_producer!(
    ContinuedModel,
    |visitor: &mut precision_wire_model::ModelVisitor<'_>| {
        let _ = visitor(&0_u8);
        Ok(Projection::Completed)
    }
);
model_producer!(
    StoppedModel,
    |_visitor: &mut precision_wire_model::ModelVisitor<'_>| Ok(Projection::Stopped)
);

#[test]
fn zero_model_deliveries_cannot_complete_validation() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"null", &memory).unwrap();
    let outcome =
        document.with_model::<ZeroModel, std::convert::Infallible>(&mut |_| panic!("no delivery"));
    assert!(
        matches!(
            outcome,
            Err(precision_project_format::ModelSourceError::Source {
                source: SourceError::Projection {
                    source: precision_wire_model::ProjectionError::ZeroRoot
                }
            })
        ),
        "{outcome:?}"
    );
}

#[test]
fn repeated_model_delivery_stops_before_the_second_sink_effect() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"null", &memory).unwrap();
    let mut effects = 0;
    let outcome = document.with_model::<TwiceModel, std::convert::Infallible>(&mut |_| {
        effects += 1;
        Ok(ControlFlow::Continue(()))
    });
    assert_eq!(effects, 1);
    assert!(matches!(
        outcome,
        Err(precision_project_format::ModelSourceError::Source {
            source: SourceError::Projection {
                source: precision_wire_model::ProjectionError::RepeatedRoot
            }
        })
    ));
}

#[test]
fn model_caller_stop_is_sticky_and_continue_after_it_is_a_protocol_refusal() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"null", &memory).unwrap();
    let mut effects = 0;
    let outcome = document.with_model::<TwiceModel, std::convert::Infallible>(&mut |_| {
        effects += 1;
        Ok(ControlFlow::Break(()))
    });
    assert_eq!(effects, 1);
    assert!(matches!(
        outcome,
        Err(precision_project_format::ModelSourceError::Source {
            source: SourceError::Projection {
                source: precision_wire_model::ProjectionError::ContinueAfterStop
            }
        })
    ));
    let outcome = document.with_model::<ContinuedModel, std::convert::Infallible>(&mut |_| {
        Ok(ControlFlow::Break(()))
    });
    assert!(matches!(
        outcome,
        Err(precision_project_format::ModelSourceError::Source {
            source: SourceError::Projection {
                source: precision_wire_model::ProjectionError::ContinueAfterStop
            }
        })
    ));
    let outcome = document
        .with_model::<StoppedModel, std::convert::Infallible>(&mut |_| panic!("no delivery"));
    assert!(matches!(
        outcome,
        Err(precision_project_format::ModelSourceError::Source {
            source: SourceError::Projection {
                source: precision_wire_model::ProjectionError::ProducerStopped
            }
        })
    ));
}

struct RejectedModel;
impl precision_wire_model::SourceModel for RejectedModel {
    type Error = std::io::Error;
    fn visit_source_failure_diagnostics(
        _: &mut Self::Error,
        _: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        Ok(ControlFlow::Continue(()))
    }
    fn with_source(
        _operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        _source: SourceNode<'_>,
        _visitor: &mut precision_wire_model::ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        Err(std::io::ErrorKind::InvalidData.into())
    }
}

struct FallbackModel;
impl precision_wire_model::SourceModel for FallbackModel {
    type Error = std::io::Error;
    fn visit_source_failure_diagnostics(
        _: &mut Self::Error,
        _: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        Ok(ControlFlow::Continue(()))
    }
    fn with_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut precision_wire_model::ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let refused = precision_fixtures::model_projection::project_model_source::<RejectedModel>(
            operation.context(),
            source,
            visitor,
        );
        assert!(
            matches!(refused, Err(precision_wire_model::ModelProjectionError::Domain { source }) if source.kind() == std::io::ErrorKind::InvalidData)
        );
        Ok(visitor(&7_u8).into())
    }
}

#[test]
fn legitimate_failed_model_alternative_does_not_poison_a_successful_branch() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"0", &memory).unwrap();
    let mut effects = 0;
    assert_eq!(
        document
            .with_model::<FallbackModel, std::convert::Infallible>(&mut |_| {
                effects += 1;
                Ok(ControlFlow::Continue(()))
            })
            .unwrap(),
        Projection::Completed
    );
    assert_eq!(effects, 1);
    let failure = document
        .with_model::<RejectedModel, std::convert::Infallible>(&mut |_| {
            panic!("failed model cannot reach its consumer")
        })
        .unwrap_err();
    assert!(
        matches!(failure, precision_project_format::ModelSourceError::Domain { source } if source.kind() == std::io::ErrorKind::InvalidData)
    );
    assert_eq!(
        document
            .with_model::<u8, std::convert::Infallible>(&mut |_| Ok(ControlFlow::Break(())))
            .unwrap(),
        Projection::Stopped
    );
    assert_eq!(
        document
            .with_model::<u8, std::convert::Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
            .unwrap(),
        Projection::Completed
    );
}

#[test]
fn first_typed_caller_failure_survives_a_later_model_protocol_violation() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"0", &memory).unwrap();
    let mut effects = 0;
    let failure = document
        .with_model::<TwiceModel, std::io::Error>(&mut |_| {
            effects += 1;
            Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                String::from_utf8(vec![0xff]).unwrap_err(),
            ))
        })
        .unwrap_err();
    assert_eq!(effects, 1);
    let precision_project_format::ModelSourceError::Visitor { source } = failure else {
        panic!("original caller failure")
    };
    assert_eq!(source.kind(), std::io::ErrorKind::UnexpectedEof);
    assert_eq!(
        source
            .get_ref()
            .unwrap()
            .downcast_ref::<std::string::FromUtf8Error>()
            .unwrap()
            .as_bytes(),
        &[0xff]
    );
}

#[test]
fn retained_occurrence_replays_directly_after_the_child_callback_without_prefix_workspace() {
    let original = assert_retained_occurrence_fits_exact_replay(b"[null,7]");
    let nested = format!("[{}null{},7]", "[".repeat(32), "]".repeat(32));
    assert_eq!(
        assert_retained_occurrence_fits_exact_replay(nested.as_bytes()),
        original
    );
}

fn assert_retained_occurrence_fits_exact_replay(bytes: &[u8]) -> u64 {
    use precision_wire_model::SourceOccurrence;
    let bounds = ResourceBounds::default();
    let admission = recording_admission::RecordingAdmission::new(&bounds);
    let memory = ScopedMemory::new(&admission);
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let mut workspace = 0;
    assert_eq!(
        document
            .project(&mut |_, root| {
                let SourceNode::Sequence(sequence) = root else {
                    panic!("sequence root")
                };
                let mut last: Option<SourceOccurrence<'_>> = None;
                let mut occurrences = 0;
                assert!(
                    sequence
                        .visit_element_occurrences(&mut |occurrence| {
                            occurrences += 1;
                            last = Some(occurrence);
                            ControlFlow::Continue(())
                        })
                        .is_continue()
                );
                assert_eq!(occurrences, 2);
                let baseline = memory.retained_bytes();
                let last = last.unwrap();
                let mut delivery_bytes = 0;
                let (first, peak) = admission.measure(|| {
                    project_source(&last, &mut |_| {
                        delivery_bytes = memory.retained_bytes() - baseline;
                        ControlFlow::Continue(())
                    })
                });
                assert_eq!(first.unwrap(), Projection::Completed);
                let replay_bytes = peak - baseline;
                workspace = replay_bytes;
                assert!(replay_bytes >= delivery_bytes && delivery_bytes > 0);
                assert_eq!(memory.retained_bytes(), baseline);
                let limit = bounds.limit(ResourceBound::PassMemory);
                let held = memory.reserve(limit - baseline - replay_bytes).unwrap();
                let mut effects = 0;
                let (replayed, repeated_peak) = admission.measure(|| {
                    project_source(&last, &mut |node| {
                        assert_eq!(
                            memory.retained_bytes(),
                            limit - replay_bytes + delivery_bytes,
                        );
                        assert!(matches!(node, SourceNode::Number("7")));
                        effects += 1;
                        ControlFlow::Continue(())
                    })
                });
                assert_eq!(replayed.unwrap(), Projection::Completed);
                assert_eq!(repeated_peak, limit);
                assert_eq!(effects, 1);
                assert_eq!(memory.retained_bytes(), limit - replay_bytes);
                drop(held);
                ControlFlow::Continue(())
            })
            .unwrap(),
        Projection::Completed
    );
    assert_eq!(memory.retained_bytes(), 0);
    workspace
}

#[test]
fn decoded_duplicate_member_occurrences_replay_their_original_values_after_enumeration() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(br#"{"a":1,"\u0061":2}"#, &memory).unwrap();
    assert_eq!(
        document
            .project(&mut |_, root| {
                let SourceNode::Object(object) = root else {
                    panic!("object root")
                };
                let mut first = None;
                let mut last = None;
                assert!(
                    object
                        .visit_member_occurrences(&mut |name, occurrence| {
                            assert_eq!(text(name), "a");
                            first.get_or_insert(occurrence);
                            last = Some(occurrence);
                            ControlFlow::Continue(())
                        })
                        .is_continue()
                );
                let first = first.unwrap();
                let last = last.unwrap();
                assert_ne!(first.position(), last.position());
                for (occurrence, expected) in [(last, "2"), (first, "1")] {
                    assert_eq!(
                        project_source(&occurrence, &mut |node| {
                            let SourceNode::Number(number) = node else {
                                panic!("number occurrence")
                            };
                            assert_eq!(number, expected);
                            ControlFlow::Continue(())
                        })
                        .unwrap(),
                        Projection::Completed
                    );
                }
                ControlFlow::Continue(())
            })
            .unwrap(),
        Projection::Completed
    );
}

#[test]
fn simultaneous_documents_keep_identical_positions_bound_to_their_original_scopes() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let first = SourceDocument::parse(b"[7]", &memory).unwrap();
    let second = SourceDocument::parse(b"[9]", &memory).unwrap();
    assert_eq!(first.project(&mut |_, node| {
        let SourceNode::Sequence(first_scope) = node else { panic!("first sequence") };
        let mut first_value = None;
        assert!(first_scope.visit_element_occurrences(&mut |occurrence| { first_value = Some(occurrence); ControlFlow::Continue(()) }).is_continue());
        let first_value = first_value.unwrap();
        assert_eq!(second.project(&mut |_, node| {
            let SourceNode::Sequence(second_scope) = node else { panic!("second sequence") };
            let mut second_value = None;
            assert!(second_scope.visit_element_occurrences(&mut |occurrence| { second_value = Some(occurrence); ControlFlow::Continue(()) }).is_continue());
            let second_value = second_value.unwrap();
            assert_eq!(first_value.position(), second_value.position());
            for (occurrence, expected) in [(second_value,"9"),(first_value,"7")] {
                assert_eq!(project_source(&occurrence, &mut |node| { assert!(matches!(node, SourceNode::Number(value) if value == expected)); ControlFlow::Continue(()) }).unwrap(), Projection::Completed);
            }
            ControlFlow::Continue(())
        }).unwrap(), Projection::Completed);
        ControlFlow::Continue(())
    }).unwrap(), Projection::Completed);
    assert_eq!(memory.retained_bytes(), 0);
}
