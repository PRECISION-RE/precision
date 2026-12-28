use std::collections::BTreeSet;
use std::ops::ControlFlow;

use precision_wire_model::{Projection, WireNode, WireText, WireValue, project};

/// Compares every node against a finite owned Serde oracle.
// The library tests include this file, where the lint is already off.
#[allow(
    clippy::panic,
    reason = "every node must match this finite model fixture"
)]
pub(crate) fn assert_wire_node(node: WireNode<'_>, expected: &serde_json::Value) {
    match node {
        WireNode::Unsigned(value) => assert_eq!(expected.as_u64(), Some(value)),
        WireNode::Boolean(value) => assert_eq!(expected.as_bool(), Some(value)),
        WireNode::Null => assert!(expected.is_null()),
        WireNode::Text(WireText::Utf8(text)) => assert_eq!(expected.as_str(), Some(text)),
        WireNode::Text(WireText::Characters(characters)) => {
            let mut text = String::new();
            assert_eq!(
                characters.visit_characters(&mut |character| {
                    text.push(character);
                    ControlFlow::Continue(())
                }),
                ControlFlow::Continue(())
            );
            assert_eq!(text.len(), characters.utf8_len());
            assert_eq!(expected.as_str(), Some(text.as_str()));
        }
        WireNode::Object(object) => {
            let Some(expected) = expected.as_object() else {
                panic!("expected model object")
            };
            let mut visited = BTreeSet::new();
            assert_eq!(
                object.visit_members(&mut |name, child| {
                    let WireText::Utf8(name) = name else {
                        panic!("declared member names are UTF-8")
                    };
                    assert!(visited.insert(name.to_owned()));
                    let Some(expected) = expected.get(name) else {
                        panic!("unexpected model member")
                    };
                    assert_wire_node(child, expected);
                    ControlFlow::Continue(())
                }),
                ControlFlow::Continue(())
            );
            assert_eq!(visited.len(), expected.len());
            let mut visits = 0;
            let stopped = object.visit_members(&mut |_, _| {
                visits += 1;
                ControlFlow::Break(())
            });
            assert_eq!(visits, usize::from(!expected.is_empty()));
            assert_eq!(
                stopped,
                if expected.is_empty() {
                    ControlFlow::Continue(())
                } else {
                    ControlFlow::Break(())
                }
            );
        }
        WireNode::Sequence(sequence) => {
            let Some(expected) = expected.as_array() else {
                panic!("expected model array")
            };
            let empty = expected.is_empty();
            let mut expected = expected.iter();
            assert_eq!(
                sequence.visit_elements(&mut |child| {
                    let Some(expected) = expected.next() else {
                        panic!("unexpected model element")
                    };
                    assert_wire_node(child, expected);
                    ControlFlow::Continue(())
                }),
                ControlFlow::Continue(())
            );
            assert!(expected.next().is_none());
            let mut visits = 0;
            let stopped = sequence.visit_elements(&mut |_| {
                visits += 1;
                ControlFlow::Break(())
            });
            assert_eq!(visits, usize::from(!empty));
            assert_eq!(
                stopped,
                if empty {
                    ControlFlow::Continue(())
                } else {
                    ControlFlow::Break(())
                }
            );
        }
        _ => panic!("unexpected model fixture node"),
    }
}

/// Projects `value` and compares its single root against `expected` inside the projection callback.
///
/// A consumer that stops at the root delivery ends the projection as stopped after one sink effect.
pub(crate) fn assert_root<V: WireValue + ?Sized>(value: &V, expected: &serde_json::Value) {
    let projected = project(value, &mut |node| {
        assert_wire_node(node, expected);
        ControlFlow::Continue(())
    });
    assert!(
        matches!(projected, Ok(precision_wire_model::Projection::Completed)),
        "fixture roots project completely"
    );
    let mut deliveries = 0;
    let stopped = project(value, &mut |_| {
        deliveries += 1;
        ControlFlow::Break(())
    });
    assert!(
        matches!(stopped, Ok(Projection::Stopped)),
        "a root stopped at its delivery projects as stopped, got {stopped:?}"
    );
    assert_eq!(deliveries, 1, "a stopped root delivers exactly once");
}
