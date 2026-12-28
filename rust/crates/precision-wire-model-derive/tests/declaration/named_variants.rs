use std::ops::ControlFlow;

use precision_wire_model::{WireNode, project};
use precision_wire_model_derive::WireModel;
use serde::Serialize;

use precision_fixtures::finite_json;

#[derive(Debug, Serialize, WireModel)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[wire(view = NamedVariantsView)]
enum NamedVariants {
    Empty,
    Named {
        #[serde(rename = "renamed-é")]
        value: u8,
        #[serde(skip_serializing_if = "Option::is_none")]
        optional: Option<String>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        sequence: Vec<u8>,
        #[serde(skip)]
        ignored: usize,
    },
}

#[test]
fn named_variant_fields_use_the_declared_serde_policies() {
    for fixture in [
        NamedVariants::Empty,
        NamedVariants::Named {
            value: 1,
            optional: None,
            sequence: vec![],
            ignored: 123,
        },
        NamedVariants::Named {
            value: 7,
            optional: Some(String::from("escaped\n𐐀")),
            sequence: vec![1, 2],
            ignored: 456,
        },
    ] {
        for _ in 0..2 {
            assert_eq!(
                finite_json(&fixture.wire_view()),
                serde_json::to_value(&fixture).unwrap()
            );
        }
        let projected = project(&fixture, &mut |node| {
            let WireNode::Object(object) = node else {
                panic!("tagged enum is an object")
            };
            let mut visits = 0;
            assert_eq!(
                object.visit_members(&mut |_, _| {
                    visits += 1;
                    ControlFlow::Break(())
                }),
                ControlFlow::Break(())
            );
            assert_eq!(visits, 1);
            ControlFlow::Continue(())
        });
        assert!(matches!(
            projected,
            Ok(precision_wire_model::Projection::Completed)
        ));
        if let NamedVariants::Named { ignored, .. } = fixture {
            assert_ne!(ignored, 0);
        }
    }
}
