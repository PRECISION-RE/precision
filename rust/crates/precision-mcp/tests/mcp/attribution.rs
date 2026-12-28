//! The attribution a request states under its `_meta` key, on top of the one the server was started with.

use precision_mcp::{AttributionMeta, AttributionMetaError};
use serde_json::json;

use crate::support::{human, llm, object};

#[test]
fn a_request_that_states_nothing_keeps_the_attribution_of_the_server() {
    let defaults = llm("agent", "bob", "model-test");

    let resolved = AttributionMeta::resolve(&defaults, &object(json!({}))).unwrap();

    assert_eq!(resolved, defaults);
}

#[test]
fn the_members_a_request_states_replace_the_ones_of_the_server_and_the_others_stay() {
    let defaults = human("mcp", "alice");

    let resolved = AttributionMeta::resolve(
        &defaults,
        &object(json!({ "precision/attribution": { "author": "carol", "model": "m", "decisionOrigin": "llm" } })),
    )
    .unwrap();

    assert_eq!(resolved.client().as_str(), "mcp");
    assert_eq!(resolved.author().as_str(), "carol");
    assert_eq!(
        resolved.model().map(|model| model.as_str().to_owned()),
        Some("m".to_owned())
    );
    assert_eq!(resolved, llm("mcp", "carol", "m"));
}

#[test]
fn a_human_decision_can_be_stated_over_a_server_that_attributes_to_a_model() {
    let defaults = llm("agent", "bob", "model-test");

    let resolved = AttributionMeta::resolve(
        &defaults,
        &object(json!({ "precision/attribution": { "decisionOrigin": "human" } })),
    )
    .unwrap();

    assert_eq!(resolved.client().as_str(), "agent");
    assert_eq!(
        resolved.model().map(|model| model.as_str().to_owned()),
        Some("model-test".to_owned())
    );
}

#[test]
fn a_key_that_is_not_an_object_a_member_that_is_not_text_and_an_unknown_origin_are_refused() {
    let defaults = human("mcp", "alice");

    let not_an_object =
        AttributionMeta::resolve(&defaults, &object(json!({ "precision/attribution": 3 })));
    let not_text = AttributionMeta::resolve(
        &defaults,
        &object(json!({ "precision/attribution": { "author": 3 } })),
    );
    let unknown = AttributionMeta::resolve(
        &defaults,
        &object(json!({ "precision/attribution": { "decisionOrigin": "robot" } })),
    );

    assert_eq!(
        not_an_object,
        Err(AttributionMetaError::NotAnObject {
            key: "precision/attribution"
        })
    );
    assert_eq!(
        not_text,
        Err(AttributionMetaError::NotText { member: "author" })
    );
    assert_eq!(
        unknown,
        Err(AttributionMetaError::UnknownOrigin {
            value: "robot".to_owned()
        })
    );
}

#[test]
fn a_name_the_attribution_refuses_is_refused_with_its_member() {
    let defaults = human("mcp", "alice");

    let refused = AttributionMeta::resolve(
        &defaults,
        &object(json!({ "precision/attribution": { "client": "" } })),
    );

    assert!(
        matches!(
            refused,
            Err(AttributionMetaError::Refused {
                member: "client",
                ..
            })
        ),
        "{refused:?}"
    );
}
