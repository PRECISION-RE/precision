//! Derived container scopes retain direct replay and bounded caller control.
#![forbid(unsafe_code)]

use precision_project_format::SourceDocument;
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use precision_wire_model::{Projection, SourceNode, project_source};
use std::ops::ControlFlow;

#[test]
fn excluded_members_preserve_remaining_order_positions_and_direct_child_replay() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(
        br#"{"kind":"first","a":1,"k\u0069nd":"second","b":[2,3]}"#,
        &memory,
    )
    .unwrap();
    assert_eq!(
        document
            .project(&mut |_, root| {
                let SourceNode::Object(original) = root else {
                    panic!("object source")
                };
                let mut original_positions = Vec::new();
                assert!(
                    original
                        .visit_member_occurrences(&mut |name, value| {
                            if !name
                                .try_equals("kind")
                                .unwrap()
                                .continue_value()
                                .expect("field name comparison must complete")
                            {
                                original_positions.push(value.position());
                            }
                            ControlFlow::Continue(())
                        })
                        .is_continue()
                );
                let mut remaining_positions = Vec::new();
                let mut visited = 0;
                let result = original.visit_source_without_member("kind", &mut |root| {
                    let SourceNode::Object(filtered) = root else {
                        panic!("filtered object source")
                    };
                    filtered.visit_member_occurrences(&mut |name, value| {
                        remaining_positions.push(value.position());
                        visited += 1;
                        assert_eq!(
                            project_source(&value, &mut |node| {
                                if name
                                    .try_equals("a")
                                    .unwrap()
                                    .continue_value()
                                    .expect("field name comparison must complete")
                                {
                                    assert!(matches!(node, SourceNode::Number("1")));
                                } else {
                                    assert_eq!(
                                        name.try_equals("b").unwrap(),
                                        ControlFlow::Continue(true)
                                    );
                                    let SourceNode::Sequence(sequence) = node else {
                                        panic!("sequence member")
                                    };
                                    let mut elements = 0;
                                    assert!(
                                        sequence
                                            .visit_source_elements(&mut |value| {
                                                elements += 1;
                                                assert_eq!(
                                                    project_source(value, &mut |node| {
                                                        assert!(matches!(
                                                            node,
                                                            SourceNode::Number("2" | "3")
                                                        ));
                                                        ControlFlow::Continue(())
                                                    })
                                                    .unwrap(),
                                                    Projection::Completed
                                                );
                                                ControlFlow::Continue(())
                                            })
                                            .is_continue()
                                    );
                                    assert_eq!(elements, 2);
                                }
                                ControlFlow::Continue(())
                            })
                            .unwrap(),
                            Projection::Completed
                        );
                        ControlFlow::Continue(())
                    })
                });
                assert_eq!(visited, 2);
                assert_eq!(remaining_positions, original_positions);
                result
            })
            .unwrap(),
        Projection::Completed
    );
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn sequence_tail_preserves_element_positions_and_handles_empty_remainders() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for (bytes, expected) in [
        (b"[]".as_slice(), 0),
        (br#"["tag"]"#, 0),
        (br#"["tag",1,2]"#, 2),
    ] {
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        assert_eq!(
            document
                .project(&mut |_, root| {
                    let SourceNode::Sequence(original) = root else {
                        panic!("sequence source")
                    };
                    let mut positions = Vec::new();
                    assert!(
                        original
                            .visit_element_occurrences(&mut |value| {
                                positions.push(value.position());
                                ControlFlow::Continue(())
                            })
                            .is_continue()
                    );
                    let mut remaining = Vec::new();
                    let flow = original.visit_source_tail(&mut |root| {
                        let SourceNode::Sequence(tail) = root else {
                            panic!("tail source")
                        };
                        tail.visit_element_occurrences(&mut |value| {
                            remaining.push(value.position());
                            assert_eq!(
                                project_source(&value, &mut |node| {
                                    assert!(matches!(node, SourceNode::Number("1" | "2")));
                                    ControlFlow::Continue(())
                                })
                                .unwrap(),
                                Projection::Completed
                            );
                            ControlFlow::Continue(())
                        })
                    });
                    assert_eq!(remaining.len(), expected);
                    assert_eq!(remaining.as_slice(), positions.get(1..).unwrap_or_default());
                    flow
                })
                .unwrap(),
            Projection::Completed
        );
    }
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn derived_scopes_preserve_first_stop_unwind_and_fresh_reuse() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let object = SourceDocument::parse(br#"{"kind":null,"a":1,"b":2}"#, &memory).unwrap();
    let sequence = SourceDocument::parse(br#"["tag",1,2]"#, &memory).unwrap();
    for document in [&object, &sequence] {
        let mut effects = 0;
        assert_eq!(
            document
                .project(&mut |_, root| {
                    let mut stop = |root: SourceNode<'_>| match root {
                        SourceNode::Object(object) => object.visit_source_members(&mut |_, _| {
                            effects += 1;
                            ControlFlow::Break(())
                        }),
                        SourceNode::Sequence(sequence) => {
                            sequence.visit_source_elements(&mut |_| {
                                effects += 1;
                                ControlFlow::Break(())
                            })
                        }
                        _ => panic!("container source"),
                    };
                    match root {
                        SourceNode::Object(object) => {
                            object.visit_source_without_member("kind", &mut stop)
                        }
                        SourceNode::Sequence(sequence) => sequence.visit_source_tail(&mut stop),
                        _ => panic!("container source"),
                    }
                })
                .unwrap(),
            Projection::Stopped
        );
        assert_eq!(effects, 1);
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = document.project(&mut |_, root| match root {
                SourceNode::Object(object) => object
                    .visit_source_without_member("kind", &mut |_| panic!("derived object unwind")),
                SourceNode::Sequence(sequence) => {
                    sequence.visit_source_tail(&mut |_| panic!("derived tail unwind"))
                }
                _ => panic!("container source"),
            });
        }));
        assert!(caught.is_err());
        assert_eq!(
            document
                .project(&mut |_, _| ControlFlow::Continue(()))
                .unwrap(),
            Projection::Completed
        );
    }
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn excluded_huge_value_has_no_owned_payload_or_replay_directory() {
    let bytes = format!("{{\"kind\":\"{}\",\"visible\":7}}", "x".repeat(200_000));
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::PassMemory, 4096);
    let memory = ScopedMemory::new(&bounds);
    let measured = allocation_counter::measure(|| {
        let document = SourceDocument::parse(bytes.as_bytes(), &memory).unwrap();
        assert_eq!(
            document
                .project(&mut |_, root| {
                    let SourceNode::Object(object) = root else {
                        panic!("object source")
                    };
                    object.visit_source_without_member("kind", &mut |root| {
                        let SourceNode::Object(filtered) = root else {
                            panic!("filtered source")
                        };
                        let mut effects = 0;
                        let flow = filtered.visit_source_members(&mut |name, value| {
                            effects += 1;
                            assert_eq!(
                                name.try_equals("visible").unwrap(),
                                ControlFlow::Continue(true)
                            );
                            assert_eq!(
                                project_source(value, &mut |node| {
                                    assert!(matches!(node, SourceNode::Number("7")));
                                    ControlFlow::Continue(())
                                })
                                .unwrap(),
                                Projection::Completed
                            );
                            ControlFlow::Continue(())
                        });
                        assert_eq!(effects, 1);
                        flow
                    })
                })
                .unwrap(),
            Projection::Completed
        );
    });
    assert!(
        measured.bytes_max <= bounds.limit(ResourceBound::PassMemory),
        "requested/Layout peak {measured:?}"
    );
    assert_eq!(memory.retained_bytes(), 0);
    eprintln!(
        "derived source scope requested/Layout peak {} bytes",
        measured.bytes_max
    );
}
