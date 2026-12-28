//! Buffered acquisition retains borrowed representation and physical source context.
#![forbid(unsafe_code)]
#![cfg(test)]

use precision_project_format::{SourceDocument, SourceError};
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use precision_wire_model::{Projection, SourceNode, project_source};
use std::ops::ControlFlow;

#[test]
fn numbers_acquire_the_owned_virtual_map_and_replay_transitively() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for (spelling, acquired) in [
        ("-0", "-0"),
        ("1.0", "1.0"),
        ("1e0", "1e+0"),
        ("1E-00", "1e-00"),
        ("18446744073709551616", "18446744073709551616"),
    ] {
        let bytes = format!("[{spelling}]");
        let document = SourceDocument::parse(bytes.as_bytes(), &memory).unwrap();
        let mut values = 0;
        assert_eq!(
            document
                .project(&mut |_, root| {
                    let SourceNode::Sequence(sequence) = root else {
                        panic!("outer sequence")
                    };
                    sequence.visit_element_occurrences(&mut |value| {
                        value
                            .visit_buffered_source_root(&mut |node| {
                                let SourceNode::Object(object) = node else {
                                    panic!("acquired number map")
                                };
                                object.visit_member_occurrences(&mut |key, value| {
                                    assert_eq!(
                                        key.try_equals("$serde_json::private::Number").unwrap(),
                                        ControlFlow::Continue(true)
                                    );
                                    assert_eq!(
                                        project_source(&value, &mut |node| {
                                            let SourceNode::Text(text) = node else {
                                                panic!("numeric text")
                                            };
                                            assert_eq!(
                                                text.try_equals(acquired).unwrap(),
                                                ControlFlow::Continue(true)
                                            );
                                            assert_eq!(text.utf8_len(), acquired.len());
                                            values += 1;
                                            ControlFlow::Continue(())
                                        })
                                        .unwrap(),
                                        Projection::Completed
                                    );
                                    ControlFlow::Continue(())
                                })
                            })
                            .unwrap()
                    })
                })
                .unwrap(),
            Projection::Completed
        );
        assert_eq!(values, 1);
    }
    let document = SourceDocument::parse(br#"[{"nested":[1e0,7]}]"#, &memory).unwrap();
    let mut shapes = Vec::new();
    document
        .project(&mut |_, node| {
            let SourceNode::Sequence(outer) = node else {
                panic!("outer")
            };
            outer.visit_element_occurrences(&mut |value| {
                value
                    .visit_buffered_source_root(&mut |node| {
                        let SourceNode::Object(object) = node else {
                            panic!("object")
                        };
                        object.visit_source_members(&mut |_, value| {
                            project_source(value, &mut |node| {
                                let SourceNode::Sequence(sequence) = node else {
                                    panic!("inner sequence")
                                };
                                sequence.visit_source_elements(&mut |value| {
                                    project_source(value, &mut |node| {
                                        shapes.push(node.shape());
                                        ControlFlow::Continue(())
                                    })
                                    .unwrap();
                                    ControlFlow::Continue(())
                                })
                            })
                            .unwrap();
                            ControlFlow::Continue(())
                        })
                    })
                    .unwrap()
            })
        })
        .unwrap();
    assert_eq!(
        shapes,
        [
            precision_wire_model::SourceShape::Object,
            precision_wire_model::SourceShape::Number
        ]
    );
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn complete_acquisition_uses_original_physical_depth_before_any_effect() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for leaf in ["0", "1e0"] {
        for depth in [126, 127, 10_000] {
            let bytes = format!("[{}{}{}]", "[".repeat(depth), leaf, "]".repeat(depth));
            let document = SourceDocument::parse(bytes.as_bytes(), &memory).unwrap();
            let mut effects = 0;
            let outcome = document.project(&mut |_, root| {
                let SourceNode::Sequence(sequence) = root else {
                    panic!("outer")
                };
                sequence.visit_element_occurrences(&mut |value| match value
                    .visit_buffered_source_root(&mut |_| {
                        effects += 1;
                        ControlFlow::Continue(())
                    }) {
                    Ok(flow) => flow,
                    Err(error) => panic!("unexpected acquisition error {error:?}"),
                })
            });
            if depth == 126 {
                assert_eq!(outcome.unwrap(), Projection::Completed);
                assert_eq!(effects, 1);
            } else {
                assert!(matches!(
                    outcome.unwrap_err(),
                    SourceError::BufferedDepth {
                        consumed: 128,
                        limit: 128,
                        ..
                    }
                ));
                assert_eq!(effects, 0);
            }
            assert_eq!(
                document
                    .project(&mut |_, _| ControlFlow::Continue(()))
                    .unwrap(),
                Projection::Completed
            );
        }
    }
    assert_eq!(memory.retained_bytes(), 0);
}

fn visit_fresh_numeric_map(
    node: SourceNode<'_>,
    acquired: &str,
    fresh_effects: &mut usize,
) -> ControlFlow<()> {
    let SourceNode::Object(object) = node else {
        panic!("fresh numeric map")
    };
    object.visit_source_members(&mut |_, value| {
        assert_eq!(
            project_source(value, &mut |node| {
                let SourceNode::Text(text) = node else {
                    panic!("fresh numeric text")
                };
                assert_eq!(
                    text.try_equals(acquired).unwrap(),
                    ControlFlow::Continue(true)
                );
                *fresh_effects += 1;
                ControlFlow::Continue(())
            })
            .unwrap(),
            Projection::Completed
        );
        ControlFlow::Break(())
    })
}

#[test]
fn huge_numeric_text_is_borrowed_and_stops_unwinds_and_reuses_cleanly() {
    let spelling = format!("9E{}", "9".repeat(100_000));
    let acquired = format!("9e+{}", "9".repeat(100_000));
    let bytes = format!("[{spelling},1]");
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::PassMemory, 4096);
    let memory = ScopedMemory::new(&bounds);
    let measured = allocation_counter::measure(|| {
        let document = SourceDocument::parse(bytes.as_bytes(), &memory).unwrap();
        let mut effects = 0;
        assert_eq!(
            document
                .project(&mut |_, node| {
                    let SourceNode::Sequence(sequence) = node else {
                        panic!("outer")
                    };
                    sequence.visit_element_occurrences(&mut |value| {
                        value
                            .visit_buffered_source_root(&mut |node| {
                                effects += 1;
                                let SourceNode::Object(object) = node else {
                                    panic!("numeric map")
                                };
                                object.visit_source_members(&mut |_, value| {
                                    project_source(value, &mut |node| {
                                        let SourceNode::Text(text) = node else {
                                            panic!("numeric text")
                                        };
                                        assert_eq!(
                                            text.try_equals(&acquired).unwrap(),
                                            ControlFlow::Continue(true)
                                        );
                                        let mut characters = 0;
                                        assert!(
                                            text.visit_characters(&mut |_| {
                                                characters += 1;
                                                ControlFlow::Break(())
                                            })
                                            .is_break()
                                        );
                                        assert_eq!(characters, 1);
                                        ControlFlow::Break(())
                                    })
                                    .unwrap();
                                    ControlFlow::Break(())
                                })
                            })
                            .unwrap()
                    })
                })
                .unwrap(),
            Projection::Stopped
        );
        assert_eq!(effects, 1);
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = document.project(&mut |_, node| {
                let SourceNode::Sequence(sequence) = node else {
                    panic!("outer")
                };
                sequence.visit_element_occurrences(&mut |value| {
                    value
                        .visit_buffered_source_root(&mut |_| panic!("buffered visitor unwind"))
                        .unwrap()
                })
            });
        }));
        assert!(caught.is_err());
        let mut fresh_effects = 0;
        assert_eq!(
            document
                .project(&mut |_, node| {
                    let SourceNode::Sequence(sequence) = node else {
                        panic!("fresh outer")
                    };
                    sequence.visit_element_occurrences(&mut |value| {
                        value
                            .visit_buffered_source_root(&mut |node| {
                                visit_fresh_numeric_map(node, &acquired, &mut fresh_effects)
                            })
                            .unwrap()
                    })
                })
                .unwrap(),
            Projection::Stopped
        );
        assert_eq!(fresh_effects, 1);
    });
    assert!(
        measured.bytes_max <= bounds.limit(ResourceBound::PassMemory),
        "requested/Layout peak {measured:?}"
    );
    assert_eq!(memory.retained_bytes(), 0);
    eprintln!(
        "buffered numeric requested/Layout peak {} bytes",
        measured.bytes_max
    );
}

#[test]
fn replayed_direct_parents_preserve_consumed_depth_through_filtered_scopes() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for depth in [125, 126] {
        let bytes = format!(
            "[{{\"kind\":null,\"ignored\":{}1e0{}}}]",
            "[".repeat(depth),
            "]".repeat(depth)
        );
        let document = SourceDocument::parse(bytes.as_bytes(), &memory).unwrap();
        let mut effects = 0;
        let outcome = document.project(&mut |_, node| {
            let SourceNode::Sequence(sequence) = node else {
                panic!("outer sequence")
            };
            sequence.visit_source_elements(&mut |value| {
                let projected = project_source(value, &mut |node| {
                    let SourceNode::Object(object) = node else {
                        panic!("replayed direct object")
                    };
                    object.visit_source_without_member("kind", &mut |node| {
                        let SourceNode::Object(filtered) = node else {
                            panic!("filtered object")
                        };
                        filtered.visit_member_occurrences(&mut |_, value| match value
                            .visit_buffered_source_root(&mut |_| {
                                effects += 1;
                                ControlFlow::Continue(())
                            }) {
                            Ok(flow) => flow,
                            Err(error) => panic!("unexpected buffered failure {error:?}"),
                        })
                    })
                });
                if depth == 125 {
                    assert_eq!(projected.unwrap(), Projection::Completed);
                } else {
                    assert_eq!(projected.unwrap(), Projection::Stopped);
                }
                if depth == 125 {
                    ControlFlow::Continue(())
                } else {
                    ControlFlow::Break(())
                }
            })
        });
        if depth == 125 {
            assert_eq!(outcome.unwrap(), Projection::Completed);
            assert_eq!(effects, 1);
        } else {
            assert!(matches!(
                outcome.unwrap_err(),
                SourceError::BufferedDepth {
                    consumed: 128,
                    limit: 128,
                    ..
                }
            ));
            assert_eq!(effects, 0);
        }
    }
    assert_eq!(memory.retained_bytes(), 0);
}
