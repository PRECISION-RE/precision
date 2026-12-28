use std::ops::ControlFlow;

use precision_wire_model::{WireNode, WireText, WireValue, project};

/// Projects `value` and converts its single root into a finite owned Serde oracle.
#[expect(
    clippy::panic,
    reason = "a projection outside the finite fixture fails the test"
)]
pub fn finite_json<V: WireValue + ?Sized>(value: &V) -> serde_json::Value {
    let mut converted = None;
    let projected = project(value, &mut |node| {
        converted = Some(finite_node_json(node));
        ControlFlow::Continue(())
    });
    assert!(
        matches!(projected, Ok(precision_wire_model::Projection::Completed)),
        "fixture roots project completely"
    );
    let Some(json) = converted else {
        panic!("a complete projection delivers its root")
    };
    json
}

#[expect(
    clippy::panic,
    reason = "a node outside this finite fixture fails the test"
)]
fn finite_node_json(node: WireNode<'_>) -> serde_json::Value {
    match node {
        WireNode::Null => serde_json::Value::Null,
        WireNode::Boolean(value) => serde_json::Value::Bool(value),
        WireNode::Unsigned(value) => serde_json::json!(value),
        WireNode::Text(WireText::Utf8(value)) => serde_json::json!(value),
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
            serde_json::Value::String(text)
        }
        WireNode::Sequence(sequence) => {
            let mut values = Vec::new();
            assert_eq!(
                sequence.visit_elements(&mut |child| {
                    values.push(finite_node_json(child));
                    ControlFlow::Continue(())
                }),
                ControlFlow::Continue(())
            );
            serde_json::Value::Array(values)
        }
        WireNode::Object(object) => {
            let mut members = serde_json::Map::new();
            assert_eq!(
                object.visit_members(&mut |name, child| {
                    let WireText::Utf8(name) = name else {
                        panic!("fixture member names are UTF-8")
                    };
                    members.insert(name.to_owned(), finite_node_json(child));
                    ControlFlow::Continue(())
                }),
                ControlFlow::Continue(())
            );
            serde_json::Value::Object(members)
        }
        _ => panic!("node outside the finite field-policy fixture"),
    }
}
