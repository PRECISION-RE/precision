use std::ops::ControlFlow;

use precision_wire_model::{Projection, WireNode, project};
use precision_wire_model_derive::WireModel;
use serde::Serialize;

use precision_fixtures::finite_json;

#[derive(Debug, Serialize, WireModel)]
#[serde(rename_all = "snake_case")]
#[wire(view = MixedExternalView)]
enum MixedExternal<T> {
    Unit,
    #[serde(rename = "renamed")]
    Newtype(T),
    Struct {
        #[serde(rename = "named")]
        value: u8,
        #[serde(skip_serializing_if = "Option::is_none")]
        optional: Option<u8>,
        #[serde(skip)]
        ignored: T,
        #[serde(with = "precision_decimal_integer::decimal_string")]
        decimal: u64,
    },
}

fn fixtures() -> Vec<MixedExternal<u8>> {
    vec![
        MixedExternal::Unit,
        MixedExternal::Newtype(7),
        MixedExternal::Struct {
            value: 1,
            optional: None,
            ignored: 9,
            decimal: u64::MAX,
        },
        MixedExternal::Struct {
            value: 2,
            optional: Some(3),
            ignored: 9,
            decimal: 0,
        },
    ]
}

#[test]
fn every_external_branch_matches_the_serde_spelling() {
    for fixture in fixtures() {
        assert_eq!(
            finite_json(&fixture.wire_view()),
            serde_json::to_value(&fixture).unwrap()
        );
    }
}

#[test]
fn a_stop_at_the_branch_member_ends_the_projection_before_the_payload() {
    let fixture = MixedExternal::Struct {
        value: 1,
        optional: Some(2),
        ignored: 0,
        decimal: 3,
    };
    let mut members_visited = 0;
    let projected = project(&fixture.wire_view(), &mut |node| match node {
        WireNode::Object(object) => object.visit_members(&mut |_, _| {
            members_visited += 1;
            ControlFlow::Break(())
        }),
        _ => panic!("mixed external enum delivers an object root"),
    });
    assert_eq!(projected, Ok(Projection::Stopped));
    assert_eq!(members_visited, 1);
}

#[test]
fn a_stop_at_the_last_payload_member_stops_the_whole_projection() {
    let fixture = MixedExternal::Struct {
        value: 1,
        optional: Some(2),
        ignored: 0,
        decimal: 3,
    };
    let mut members_visited = 0;
    let projected = project(&fixture.wire_view(), &mut |node| {
        let WireNode::Object(outer) = node else {
            panic!("mixed external enum delivers an object root")
        };
        outer.visit_members(&mut |_, branch| {
            let WireNode::Object(payload) = branch else {
                panic!("struct payload delivers an object branch")
            };
            payload.visit_members(&mut |_, _| {
                members_visited += 1;
                if members_visited == 3 {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            })
        })
    });
    assert_eq!(projected, Ok(Projection::Stopped));
    assert_eq!(members_visited, 3);
}
